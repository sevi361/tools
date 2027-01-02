//! One device test of `Dfu::send_entered`: gaster, then the patched iBSS,
//! whose upload the device ends itself. It stops when the iBSS shows up on
//! USB, and writes nothing to the device.
//!
//! `ibss_no_reset DATA BOARD`: DATA is an orchard checkout, BOARD the device
//! in DFU mode, just entered. With `--prepare` in front nothing is done on
//! USB: the iBSS is made and kept in the cache.
use orchard_boards::catalog::Catalog;
use orchard_boards::firmware_build::Boot;
use orchard_boards::{boot_firmware, pack};
use orchard_cache::store::Store;
use orchard_cache::{Code, Error, Result};
use orchard_device::host::Connect;
use orchard_device::select::Selector;
use orchard_device::session::Session;
use orchard_device::usb;
use orchard_usb::dfu::Ending;
use orchard_usb::{Host, Mode};
use std::path::Path;
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let prepare = args.first().is_some_and(|a| a == "--prepare");
    if prepare {
        args.remove(0);
    }
    let [data, board] = args.as_slice() else {
        return Err(Error::new(Code::InvalidInput, "ibss_no_reset [--prepare] DATA BOARD"));
    };
    let catalog = Catalog::open(Path::new(data))?;
    let board = catalog.board(board)?;
    let two_stage = pack::two_stage(&catalog.board_chip(&board)?);
    let store = Store::open(None)?;
    let plan = boot_firmware::Plan::new(&catalog, &board, Some("iboot"))?;
    let mut firmware = plan.prepare(&board, &store, &Boot { chain: Some("iboot"), keys: None, im4m: None })?;
    firmware.check_acquisition()?;
    let worker = Host.gaster_worker(&store)?;
    if prepare {
        println!("prepared; keys still to read from the device: {}", firmware.needs_device());
        return Ok(());
    }

    let selector = Selector { mode: Some(Mode::Dfu), ..Selector::default() };
    let mut session = Session::start(Host, &selector, Some(Duration::from_secs(180)))?;
    let here = session.device().identity.clone();
    if here.pwned.is_some() || here.iboot.is_none() {
        return Err(Error::new(Code::InvalidInput, "the device is not in a DFU mode just entered"));
    }
    println!("entering the boot ROM");
    session.gaster(None, &worker)?;
    if firmware.needs_device() {
        firmware.acquire(|bags| session.gaster(Some(bags), &worker))?;
    }
    let images = firmware.finish(&store)?;
    let version = session.device().identity.iboot.clone().unwrap_or_default();

    let start = Instant::now();
    let mut dfu = session.dfu()?;
    let ending = dfu.send_entered(&version, pack::file(&images, "ibss.img4")?, Duration::from_secs(60)).map_err(usb::error)?;
    drop(dfu);
    println!("ending: {ending:?} after {:.2} s", start.elapsed().as_secs_f64());
    if ending == Ending::NotSent {
        return Err(Error::new(Code::Usb, "gaster's commands did not take: nothing was sent"));
    }
    let mode = if two_stage { Mode::Dfu } else { Mode::Recovery };
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if session.wait_for(mode, Duration::from_secs(1)).is_ok_and(|d| d.identity.pwned.is_none() && d.identity.iboot.is_none()) {
            println!("the iBSS is on USB {:.2} s after the upload began", start.elapsed().as_secs_f64());
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(Error::new(Code::Timeout, "the iBSS did not show up within 20 s"))
}
