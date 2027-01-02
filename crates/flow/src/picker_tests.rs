//! Several devices on USB, for a program with a picker: none is settled on
//! while another has yet to say which one it is, the one question lists
//! them all, and after it no other device is the run's.
use crate::*;

fn pad() -> Device {
    Device {
        id: DeviceId("0xA1".into()),
        board: "j71".into(),
        name: "iPad Air (Wi-Fi)".into(),
        model: Model::IpadHome,
        sequence: Sequence::HomePower,
        support: Support::Supported,
        os: OsVersion::Exact(Version(12, 5, 5)),
        routes: Routes { access: vec![Access { named: false, helper: Helper::Checkra1n, versions: vec![(Version(12, 0, 0), Some(Version(12, 5, 8)))] }], boot: vec![Start::Ibss, Start::Checkra1n], kdfu: false, from_dfu: false },
        arm: false,
        a11: false,
        passcode: None,
        whole_device: false,
    }
}

/// An iPhone 4s running a Linux of ours: it tells its board, no ECID.
fn phone() -> Device {
    let routes = Routes { access: Vec::new(), boot: vec![Start::Ibss], kdfu: true, from_dfu: false };
    Device { id: DeviceId("board-n94".into()), board: "n94".into(), name: "iPhone 4s".into(), model: Model::IphoneHome, os: OsVersion::Unknown, routes, arm: true, ..pad() }
}

fn other(name: &str, mode: &str) -> Other {
    Other { name: name.into(), mode: mode.into(), held_by: None, at: String::new(), id: None }
}

/// The terminal's flow, which picks; `picks` off: the window's.
fn flow(picks: bool) -> Flow {
    let options = Options { wait_for_start: true, restart_linux: true, settles_storage: true, picks_device: picks, ..Options::default() };
    let flow = Flow { options, ..Flow::new() };
    step(App::Installer, flow, Event::Started).0
}

/// The same, with its system asked in the flow.
fn asking(picks: bool) -> Flow {
    Flow { asks_system: true, ..flow(picks) }
}

fn steps(mut flow: Flow, events: Vec<Event>) -> (Flow, Vec<Effect>) {
    let mut effects = Vec::new();
    for event in events {
        let (next, mut more) = step(App::Installer, flow, event);
        flow = next;
        effects.append(&mut more);
    }
    (flow, effects)
}

/// As USB had it on 2026-12-30: both listed, the phone told at once.
fn phone_first() -> Vec<Event> {
    vec![Event::Others(vec![other("iPad", "ipados"), Other { id: Some(phone().id), ..other("Omarchy", "linux") }]), Event::Attached { device: phone(), mode: UsbMode::Installed }]
}

fn ids(flow: &Flow) -> Vec<DeviceId> {
    match &flow.state {
        State::Several { devices } => devices.iter().map(|seen| seen.device.id.clone()).collect(),
        other => panic!("{other:?}"),
    }
}

/// 2026-12-30, an iPad Air in iPadOS and an iPhone 4s running Linux: the
/// phone was taken at 1.4 s (its storage read, its files fetched, "Device"
/// answered, "System" asked), and the iPad at 4.7 s threw all of it away.
/// Nothing is settled before both have said which ones they are, and then
/// there is the one question.
#[test]
fn a_device_is_not_settled_on_while_another_has_yet_to_say_which_one_it_is() {
    let (waits, e) = steps(flow(true), phone_first());
    assert_eq!(ids(&waits), [phone().id]);
    // Nobody waits for the iPad: both are there to pick from at once.
    assert_eq!(rows(&waits), ["iPad: silent", "iPhone 4s"]);
    assert!(waits.timer().is_none());
    // Nothing of the phone's: no storage read, no board files, no system.
    assert!(!e.iter().any(|e| matches!(e, Effect::ReadStorage(_) | Effect::UseSystem(_) | Effect::Fetch(_))), "{e:?}");
    assert!(waits.assets.board.is_none() && waits.state.device().is_none());
    // The iPad says which one it is: asked, with both.
    let (asked, e) = steps(waits, vec![Event::Attached { device: pad(), mode: UsbMode::Normal }, Event::Others(vec![other("iPad Air (Wi-Fi)", "ipados"), other("iPhone 4s", "linux")])]);
    assert_eq!(ids(&asked), [phone().id, pad().id]);
    assert_eq!(rows(&asked), ["iPad Air (Wi-Fi)", "iPhone 4s"]);
    assert!(!e.iter().any(|e| matches!(e, Effect::ReadStorage(_) | Effect::UseSystem(_))), "{e:?}");
    // The pick is found as if it were alone.
    let (picked, _) = steps(asked, vec![Event::ChooseDevice(pad().id)]);
    assert!(matches!(&picked.state, State::Found { device, mode: UsbMode::Normal, .. } if device.id == pad().id), "{:?}", picked.state);
    assert_eq!(picked.chosen, Some(pad().id));
    // The window, which has no picker, is as it was: the first is found,
    // and the second makes "more than one device".
    let (window, _) = steps(flow(false), phone_first());
    assert!(matches!(window.state, State::Found { .. }), "{:?}", window.state);
    let (window, _) = steps(window, vec![Event::Attached { device: pad(), mode: UsbMode::Normal }]);
    assert!(matches!(window.state, State::Several { .. }));
}

/// What a running Linux calls itself is told for every device, so the
/// picker names it.
#[test]
fn the_picker_knows_what_each_linux_runs() {
    let (flow, _) = steps(flow(true), phone_first());
    let (flow, _) = steps(flow, vec![Event::RunsOn { device: phone().id, name: Some("Omarchy A".into()) }]);
    assert_eq!(flow.runs_on(&phone().id), Some("Omarchy A"));
    // Picked: it is the run's device's name too, for its own step.
    let (picked, _) = steps(flow.clone(), vec![Event::ChooseDevice(phone().id)]);
    assert_eq!(picked.runs.as_deref(), Some("Omarchy A"));
    let (flow, _) = steps(flow, vec![Event::Detached { id: phone().id }]);
    assert_eq!(flow.runs_on(&phone().id), None);
}

/// A device that never says which one it is (locked, not trusted, in a
/// broken DFU mode) is listed at once beside the known one. Unplugged, the
/// known one is the only one.
#[test]
fn a_device_that_never_says_which_one_it_is_is_listed_and_waited_for_by_nobody() {
    let (flow, _) = steps(flow(true), phone_first());
    // (USB names the phone properly a moment later.)
    let (asked, e) = steps(flow, vec![Event::Others(vec![other("iPad", "ipados"), other("iPhone 4s", "linux")])]);
    assert!(e.is_empty() && asked.timer().is_none() && !asked.refusing());
    assert_eq!(rows(&asked), ["iPad: silent", "iPhone 4s"]);
    let (picked, _) = steps(asked.clone(), vec![Event::ChooseDevice(phone().id)]);
    assert!(matches!(&picked.state, State::Found { device, .. } if device.id == phone().id), "{:?}", picked.state);
    // Unplugged instead: the phone is the only one, found as ever, with
    // its storage read from here.
    let (alone, e) = steps(asked, vec![Event::Others(Vec::new())]);
    assert!(matches!(&alone.state, State::Found { device, mode: UsbMode::Installed, .. } if device.id == phone().id), "{:?}", alone.state);
    assert!(e.contains(&Effect::ReadStorage(phone().id)), "{e:?}");
    assert!(alone.chosen.is_none());
}

/// 2027-01-02: an iPhone 5 in m1n1 and an iPhone 4s whose DFU mode named
/// nothing. "More than one device connected, unplug the ones you don't
/// want" was all that was offered. Both are rows to pick from; the picked
/// one is waited for at its port and is the run's once it says who it is.
#[test]
fn devices_that_all_say_nothing_are_picked_by_their_port() {
    let at = |port: &str, mode: &str| Other { at: port.into(), ..other("Apple device", mode) };
    let (two, e) = steps(flow(true), vec![Event::Others(vec![at("0x11", "m1n1"), at("0x12", "dfu")])]);
    assert!(e.is_empty() && matches!(two.state, State::Connect) && !two.refusing() && two.in_the_way().is_empty());
    assert_eq!(rows(&two), ["Apple device: silent", "Apple device: silent"]);
    // A port nobody is at picks nothing.
    assert!(steps(two.clone(), vec![Event::ChooseAt("0x13".into())]).0.chosen.is_none());
    let (waits, e) = steps(two, vec![Event::ChooseAt("0x12".into())]);
    assert!(e.is_empty() && !waits.refusing() && waits.picks().is_empty());
    assert_eq!(waits.chosen.as_ref().and_then(crate::picked_port), Some("0x12"));
    assert_eq!(waits.chosen_mode, "dfu");
    // The other one, known by now to be at its own port, is never it.
    let mut heard = waits.clone();
    heard.beside = vec![Other { id: Some(pad().id), ..at("0x11", "m1n1") }];
    assert_eq!(steps(heard.clone(), vec![Event::Attached { device: pad(), mode: UsbMode::M1n1 }]).0, heard);
    // Another may be chosen.
    assert!(steps(waits.clone(), vec![Event::ChooseAgain]).0.chosen.is_none());
    // It says who it is: it is the run's, under its own id from here.
    let (found, _) = steps(waits, vec![Event::Attached { device: phone(), mode: UsbMode::Dfu }]);
    assert!(matches!(&found.state, State::Found { device, .. } if device.id == phone().id), "{:?}", found.state);
    assert_eq!(found.chosen, Some(phone().id));
}

/// The list as the screen has it.
fn rows(flow: &Flow) -> Vec<String> {
    flow.picks()
        .iter()
        .map(|pick| match pick {
            Pick::Known(seen) => seen.device.name.clone(),
            Pick::Silent(other) => format!("{}: silent", other.name),
        })
        .collect()
}

/// After the pick, a second device is never the run's: not one that was
/// there, and not one plugged in later. The same holds for a device that
/// was settled on as the only one: the question that is open stays.
#[test]
fn a_second_device_after_the_pick_is_never_the_runs() {
    let both = || vec![other("iPad Air (Wi-Fi)", "ipados"), other("iPhone 4s", "linux")];
    let (flow_, _) = steps(flow(true), phone_first());
    let (picked, _) = steps(flow_, vec![Event::Attached { device: pad(), mode: UsbMode::Normal }, Event::Others(both()), Event::ChooseDevice(pad().id)]);
    // The runtime narrows the run to it, and tells who is beside it.
    let (picked, _) = steps(picked, vec![Event::Others(Vec::new()), Event::Beside(both())]);
    let before = picked.state.clone();
    for event in [
        Event::Attached { device: phone(), mode: UsbMode::Installed },
        Event::Attached { device: Device { id: DeviceId("0xC3".into()), name: "iPhone X".into(), board: "d22".into(), ..pad() }, mode: UsbMode::Dfu },
        Event::Others(both()),
    ] {
        let (after, e) = steps(picked.clone(), vec![event]);
        assert_eq!(after.state, before);
        assert_eq!(after.chosen, Some(pad().id));
        assert!(!after.refusing() && e.is_empty(), "{e:?}");
    }
    // Settled on as the only one, a question open ("Choose a system"),
    // and then the iPad is plugged in: the phone stays the run's.
    let (alone, _) = steps(asking(true), vec![Event::Attached { device: phone(), mode: UsbMode::Installed }, Event::Systems(systems())]);
    assert!(matches!(alone.state, State::ChooseSystem { .. }), "{:?}", alone.state);
    let question = alone.state.clone();
    let (stays, _) = steps(alone, vec![Event::Others(vec![other("iPad", "ipados"), other("iPhone 4s", "linux")]), Event::Attached { device: pad(), mode: UsbMode::Normal }]);
    assert_eq!(stays.state, question);
    assert_eq!(stays.chosen, Some(phone().id));
    assert!(stays.others.is_empty() && stays.beside.len() == 2 && !stays.refusing());
    // Its own device under its ECID (it told only its board in Linux) is
    // no other device: left to the state it is in.
    let own = Device { id: DeviceId("0x94".into()), ..phone() };
    let (found, _) = steps(flow(true), vec![Event::Attached { device: phone(), mode: UsbMode::Installed }]);
    let (window, _) = steps(flow(false), vec![Event::Attached { device: phone(), mode: UsbMode::Installed }]);
    let event = || Event::Attached { device: own.clone(), mode: UsbMode::Recovery };
    assert_eq!(steps(found, vec![event()]).0.state, steps(window, vec![event()]).0.state);
}

/// The other device unplugged after the pick: nothing changes for the run.
#[test]
fn the_other_device_leaving_after_the_pick_changes_nothing() {
    let both = || vec![other("iPad Air (Wi-Fi)", "ipados"), other("iPhone 4s", "linux")];
    let (flow_, _) = steps(flow(true), phone_first());
    let (picked, _) = steps(flow_, vec![Event::Attached { device: pad(), mode: UsbMode::Normal }, Event::Others(both()), Event::ChooseDevice(pad().id), Event::Others(Vec::new()), Event::Beside(both())]);
    let before = picked.state.clone();
    let (after, e) = steps(picked, vec![Event::Detached { id: phone().id }, Event::Beside(Vec::new())]);
    assert_eq!(after.state, before);
    assert!(e.is_empty() && after.beside.is_empty() && after.chosen == Some(pad().id));
    // The pick itself unplugged: the run waits for it, and for no other.
    let (gone, _) = steps(after, vec![Event::Detached { id: pad().id }]);
    assert!(gone.awaits_chosen().is_some_and(|device| device.id == pad().id), "{:?}", gone.state);
    let (gone, _) = steps(gone, vec![Event::Attached { device: phone(), mode: UsbMode::Installed }]);
    assert!(matches!(gone.state, State::Connect), "{:?}", gone.state);
}

/// The pick leaves USB for a moment (a restart, another program's turn):
/// the others, which the runtime lists again then, are no reason to stop.
#[test]
fn the_others_are_not_in_the_way_while_the_pick_is_off_usb() {
    let both = || vec![other("iPad Air (Wi-Fi)", "ipados"), other("iPhone 4s", "linux")];
    let (flow_, _) = steps(flow(true), phone_first());
    let (picked, _) = steps(flow_, vec![Event::Attached { device: pad(), mode: UsbMode::Normal }, Event::Others(both()), Event::ChooseDevice(pad().id), Event::Others(Vec::new()), Event::Beside(both())]);
    let (gone, _) = steps(picked, vec![Event::Detached { id: pad().id }, Event::Others(vec![other("iPhone 4s", "linux"), other("iPhone 5", "ios")]), Event::Beside(Vec::new())]);
    assert!(gone.awaits_chosen().is_some() && !gone.refusing() && gone.in_use().is_none(), "{:?}", gone.others);
    // Back: still none in the way, before the runtime lists them anew.
    let (back, _) = steps(gone.clone(), vec![Event::Attached { device: pad(), mode: UsbMode::Normal }]);
    assert!(matches!(back.state, State::Found { .. }) && !back.refusing() && back.beside.len() == 2, "{:?}", back.state);
    // Choosing another lists them as before.
    let (again, _) = steps(gone.clone(), vec![Event::ChooseAgain]);
    assert!(again.chosen.is_none() && again.others.len() == 2, "{:?}", again.state);
    // Other work on the pick itself is still said.
    let held = Other { held_by: Some("gaster".into()), ..other(&pad().name, "dfu") };
    let (held, _) = steps(gone, vec![Event::Others(vec![held])]);
    assert!(held.refusing() && held.in_use().is_some());
}

/// Where a tool takes the first device it finds, the one beside the pick
/// is in the way at that moment, and only then: the iPad Air's checkra1n
/// (its helper's start, and its start where that is the route), not its
/// start by the patched iBSS.
#[test]
fn the_other_device_is_in_the_way_only_of_a_tool_that_takes_any() {
    let beside = vec![other("iPad Air (Wi-Fi)", "ipados"), other("iPhone 4s", "linux")];
    let with = |state: State, options: Options| Flow { state, options, chosen: Some(pad().id), beside: beside.clone(), ..Flow::new() };
    let picks = || Options { picks_device: true, wait_for_start: true, ..Options::default() };
    let round = |why| State::DfuAgain { device: pad(), why, seen: Some(UsbMode::Normal), recovery: None, again: false, awaits_start: true, by_hand: false, started: false };
    // The install, started by the patched iBSS (the default): addressed
    // to the device.
    assert!(!with(round(Again::Install), picks()).refusing());
    assert!(!with(State::CreateAccount { device: pad(), account: Account::default(), env: None, erase_approved: false, slow: false }, picks()).refusing());
    // Started with checkra1n by choice: it takes any device.
    let checkra1n = Options { start: Some(Start::Checkra1n), ..picks() };
    assert!(with(round(Again::Install), checkra1n).refusing());
    // The split's helper, started by checkra1n's own start of iOS: that
    // waits for the device by itself.
    assert!(!with(round(Again::Prepare), picks()).refusing());
    // Found, the system and the account: never.
    assert!(!with(State::Found { device: pad(), mode: UsbMode::Normal, confirm_skip: false, restart: false }, picks()).refusing());
}

fn systems() -> Vec<System> {
    let offer = |name: &str| Offer::new(Channel::new(name, name == "edge").unwrap(), rules::Orchard::Dev);
    vec![System { id: "omarchy-a".into(), name: "Omarchy A".into(), formerly: Vec::new(), unavailable: Unavailable::default(), channels: vec![offer("stable"), offer("edge")] }]
}
