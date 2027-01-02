//! An upload to a boot ROM gaster has entered, which the device ends itself.
//!
//! A boot ROM runs an image after a USB reset by the host: its bus-reset
//! handler sees the finished upload (state 8), sets "finished" and wakes the
//! download routine, which stops USB and returns the image. On an iPad Air a
//! Mac can lose the device over that reset: it looks for it again at once,
//! while the image starts, and gives the port up ("persistent enumeration
//! failures") until the cable is replugged.
//!
//! The same handler can run without a reset. The boot ROM's DFU interface
//! has a callback for GET_INTERFACE, unset, right behind the one for the bus
//! reset. gaster's copy command, there as long as its own DFU session lasts,
//! writes the bus-reset handler into both. After the upload one
//! GET_INTERFACE request then ends the session, and the device leaves USB by
//! itself. A bus reset still ends it too (gaster had taken that callback
//! out). Nothing else in the boot ROM changes, and the handler does nothing
//! before the upload is complete.
use super::{class, reply_may_be_lost, Dfu, DNLOAD, GETSTATUS, UPLOAD};
use crate::error::{During, Fault};
use crate::wire::{Deadline, Request, Target};
use crate::{Error, Kind};
use std::time::{Duration, Instant};

/// How an upload to an entered boot ROM ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The device left USB by itself to run the image.
    Device,
    /// It did not, and the host reset it, as [`Dfu::send`] does.
    Reset,
    /// Nothing of the image was sent: this boot ROM is not known, or
    /// gaster's commands do not answer in this session. The image goes the
    /// usual way: a new DFU session, then [`Dfu::send`].
    NotSent,
}

/// Where a boot ROM has what this needs.
struct Rom {
    /// The version in its serial number (`SRTG`).
    version: &'static str,
    /// Where gaster's handler reads its commands: the load area's start.
    commands: u64,
    /// The DFU interface's bus-reset callback; GET_INTERFACE's is the next.
    callbacks: u64,
    /// The boot ROM's own bus-reset handler.
    handler: u64,
}

const fn rom(version: &'static str, commands: u64, callbacks: u64, handler: u64) -> Rom {
    Rom { version, commands, callbacks, handler }
}

/// The first two addresses are gaster's (`insecure_memory_base`,
/// `dfu_handle_bus_reset`), the handler is read from each boot ROM.
const ROMS: [Rom; 9] = [
    rom("iBoot-1704.10", 0x1_8038_0000, 0x1_8008_6ca0, 0x1_0000_d36c), // A7
    rom("iBoot-1992.0.0.1.19", 0x1_8038_0000, 0x1_8008_8898, 0x1_0000_f210), // A8
    rom("iBoot-1991.0.0.2.16", 0x1_8038_0000, 0x1_8008_8e18, 0x1_0001_2210), // A8X
    rom("iBoot-2234.0.0.3.3", 0x1_8038_0000, 0x1_8008_7928, 0x1_0000_f4dc), // A9, S8000
    rom("iBoot-2234.0.0.2.22", 0x1_8038_0000, 0x1_8008_7928, 0x1_0000_f4dc), // A9, S8003
    rom("iBoot-2481.0.0.2.1", 0x1_8000_0000, 0x1_8004_c3a8, 0x1_0000_e3e0), // A9X
    rom("iBoot-2696.0.0.1.33", 0x1_800b_0000, 0x1_8008_8b78, 0x1_0000_e2dc), // A10
    rom("iBoot-3135.0.0.2.3", 0x1_800b_0000, 0x1_8008_8a88, 0x1_0000_e3ac), // A10X
    rom("iBoot-3332.0.0.1.23", 0x1_8001_c000, 0x1_8000_8668, 0x1_0000_bfec), // A11
];

/// gaster's copy command, and what its handler answers after a command.
const COPY: u64 = 0x6d65_6d63_6d65_6d63;
const DONE: u64 = 0x646f_6e65_646f_6e65;
/// UPLOAD with this value runs the command.
const RUN: u16 = 0xffff;

/// GET_INTERFACE, a standard read of one byte.
const GET_INTERFACE: Request = Request { target: Target::StandardInterface, request: 10, value: 0 };

const COMMAND: Duration = Duration::from_secs(1);
/// How long the device gets to leave USB before the host resets it.
const LEAVING: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(20);

fn words(words: &[u64]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

impl Dfu {
    /// Sends an image to a boot ROM gaster has entered and lets the device
    /// end the upload itself, without a USB reset. `version` is the boot
    /// ROM's (`Identity::iboot`). It must still be in the DFU session gaster
    /// left it in: a CLRSTATUS or a new session takes gaster's commands away.
    pub fn send_entered(&mut self, version: &str, image: &[u8], timeout: Duration) -> Result<Ending, Error> {
        self.upload_entered(version, image, &Deadline::after(timeout)).during("DFU send to an entered boot ROM")
    }

    fn upload_entered(&mut self, version: &str, image: &[u8], deadline: &Deadline) -> Result<Ending, Fault> {
        if image.is_empty() {
            return Err(Fault::invalid("the image is empty"));
        }
        let Some(rom) = ROMS.iter().find(|rom| rom.version.eq_ignore_ascii_case(version)) else {
            return Ok(Ending::NotSent);
        };
        deadline.left()?;
        // Nothing of the image is sent yet, so whatever goes wrong here
        // leaves the usual way open.
        if !self.set_callbacks(rom, deadline).unwrap_or(false) {
            return Ok(Ending::NotSent);
        }
        let closing = self.blocks(image, deadline)?;
        self.close(closing, deadline)?;
        // The device may be gone before it answers.
        let asked = reply_may_be_lost(self.usb.control_in(GET_INTERFACE, 1, COMMAND));
        if asked.is_ok() && self.leaves(LEAVING) {
            return Ok(Ending::Device);
        }
        self.usb.reset()?;
        Ok(Ending::Reset)
    }

    /// Points both callbacks at the bus-reset handler and reads them back.
    fn set_callbacks(&mut self, rom: &Rom, deadline: &Deadline) -> Result<bool, Fault> {
        let data = rom.commands + 5 * 8;
        let set = [COPY, 0, rom.callbacks, data, 16, rom.handler, rom.handler];
        if self.command(&words(&set), 16, deadline)? != words(&[DONE, rom.callbacks]) {
            return Ok(false);
        }
        let answer = rom.commands + 2 * 8;
        let read = [COPY, 0, answer, rom.callbacks, 16];
        Ok(self.command(&words(&read), 32, deadline)? == words(&[DONE, answer, rom.handler, rom.handler]))
    }

    /// One of gaster's commands, as gaster sends it: a download to the load
    /// area's start with 16 bytes the boot ROM cuts off, closed through
    /// three status reads, then the request that runs it.
    fn command(&mut self, command: &[u8], reply: u16, deadline: &Deadline) -> Result<Vec<u8>, Fault> {
        for data in [command, &[0; 16], &[]] {
            self.usb.control_out(class(DNLOAD, 0), data, deadline.left()?.min(COMMAND))?;
        }
        for _ in 0..3 {
            self.usb.control_in(class(GETSTATUS, 0), 6, deadline.left()?.min(COMMAND))?;
        }
        self.usb.control_in(class(UPLOAD, RUN), reply, deadline.left()?.min(COMMAND))
    }

    /// Whether the device leaves USB within `limit`. It is only looked for,
    /// not asked: a request would reach it while it goes.
    fn leaves(&mut self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        loop {
            match self.usb.present() {
                Ok(false) => return true,
                Err(e) if e.kind == Kind::Disconnected => return true,
                _ => {}
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(LOOK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::fake::{FakeUsb, Log, Op};

    const LONG: Duration = Duration::from_secs(20);
    const TAKEN: &[u8] = &[0, 0, 0, 0, 5, 0];
    const A7: &str = "iBoot-1704.10";
    const HANDLER: u64 = 0x1_0000_d36c;
    const CALLBACKS: u64 = 0x1_8008_6ca0;

    /// The answers to a command: three statuses, then its reply.
    fn answers(reply: Vec<u8>) -> Vec<Vec<u8>> {
        vec![TAKEN.to_vec(), TAKEN.to_vec(), TAKEN.to_vec(), reply]
    }

    fn set() -> Vec<Vec<u8>> {
        let mut all = answers(words(&[DONE, CALLBACKS]));
        all.extend(answers(words(&[DONE, 0x1_8038_0010, HANDLER, HANDLER])));
        all
    }

    fn dfu(replies: Vec<Vec<u8>>, leaves: bool) -> (Dfu, Log<Op>) {
        let fake = FakeUsb { replies: replies.into(), leaves_after: leaves.then_some(GET_INTERFACE.request), ..FakeUsb::default() };
        let log = fake.log.clone();
        (Dfu { usb: Box::new(fake) }, log)
    }

    /// The callbacks' answers, one block's status and the closing two.
    fn upload(last: &[&[u8]]) -> Vec<Vec<u8>> {
        let mut all = set();
        all.extend([TAKEN, TAKEN, TAKEN].iter().chain(last).map(|r| r.to_vec()));
        all
    }

    #[test]
    fn the_device_ends_the_upload_without_a_reset() {
        let (mut dfu, log) = dfu(upload(&[&[0]]), true);
        assert_eq!(dfu.send_entered(A7, &[7; 100], LONG).unwrap(), Ending::Device);
        let log = log.borrow();
        assert!(!log.contains(&Op::Reset));
        assert_eq!(log.last(), Some(&Op::In(GET_INTERFACE, 1)));
        let set = words(&[COPY, 0, CALLBACKS, 0x1_8038_0028, 16, HANDLER, HANDLER]);
        assert_eq!(log[0], Op::Out(class(DNLOAD, 0), set));
        assert_eq!(log[1], Op::Out(class(DNLOAD, 0), vec![0; 16]));
        assert_eq!(log[2], Op::Out(class(DNLOAD, 0), vec![]));
        assert_eq!(log[6], Op::In(class(UPLOAD, 0xffff), 16));
    }

    #[test]
    fn a_lost_answer_is_no_failure_when_the_device_is_gone() {
        let (mut dfu, log) = dfu(upload(&[]), true);
        assert_eq!(dfu.send_entered(A7, &[7; 100], LONG).unwrap(), Ending::Device);
        assert!(!log.borrow().contains(&Op::Reset));
    }

    #[test]
    fn a_device_that_stays_is_reset() {
        let (mut dfu, log) = dfu(upload(&[&[0]]), false);
        assert_eq!(dfu.send_entered(A7, &[7; 100], LONG).unwrap(), Ending::Reset);
        assert_eq!(log.borrow().last(), Some(&Op::Reset));
    }

    /// A session without gaster's handler, a reply left from another
    /// command, or callbacks that did not take: no block of the image goes.
    #[test]
    fn nothing_is_sent_unless_the_callbacks_are_set() {
        let mut wrong = answers(words(&[DONE, CALLBACKS]));
        wrong.extend(answers(words(&[DONE, 0x1_8038_0010, HANDLER, 0])));
        for replies in [vec![], answers(vec![]), answers(words(&[DONE, 1])), wrong] {
            let (mut dfu, log) = dfu(replies, false);
            assert_eq!(dfu.send_entered(A7, &[7; 100], LONG).unwrap(), Ending::NotSent);
            let log = log.borrow();
            assert!(!log.contains(&Op::Reset) && !log.contains(&Op::In(GET_INTERFACE, 1)));
            assert!(!log.iter().any(|op| matches!(op, Op::Out(_, data) if data.starts_with(&[7; 100]))));
        }
    }

    #[test]
    fn an_unknown_boot_rom_gets_no_request() {
        let (mut dfu, log) = dfu(vec![], false);
        assert_eq!(dfu.send_entered("iBoot-3332.0.0.1.14", &[7], LONG).unwrap(), Ending::NotSent);
        assert!(log.borrow().is_empty());
        assert_eq!(dfu.send_entered(A7, &[], LONG).unwrap_err().kind, Kind::Invalid);
    }

    #[test]
    fn a_failed_block_stops_before_the_ending() {
        let mut replies = set();
        replies.push(vec![0, 0, 0, 0, 10, 0]);
        let (mut dfu, log) = dfu(replies, true);
        assert_eq!(dfu.send_entered(A7, &[7; 100], LONG).unwrap_err().kind, Kind::Unexpected);
        assert!(!log.borrow().contains(&Op::In(GET_INTERFACE, 1)));
    }
}
