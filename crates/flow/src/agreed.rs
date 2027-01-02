//! What of the storage was agreed on before the device left its system,
//! and whether the storage the install system then reads is that storage.
//! An agreement never erases anything by itself: it is held against the
//! layout read, and where it doesn't hold the person is asked again.
use crate::{DeviceId, Goes, Layout, GB};

/// What was agreed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Agreed {
    /// The system goes beside the device's own, where that erases nothing.
    Beside,
    /// The place the storage showed for it ([`Layout::goes`]), with what
    /// that erases.
    As(Place),
    /// The device's own system goes, with everything named.
    Whole(Whole),
    /// The room this run made beside the device's own system, which was
    /// resized to this many GB: the system goes into it, and nothing is
    /// erased for it but the room itself, where the split left it as a
    /// partition. `room`: its bytes, as the split was to make them.
    Made { ipados_gb: u32, room: u64 },
}

/// A place for the system on a storage that was read: what the install
/// erases there, the device's own system beside it, and the bytes it gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The partitions it erases: name and whole GB.
    pub erased: Vec<(String, u32)>,
    /// The device's own system, which stays, in whole GB.
    pub ipados_gb: u32,
    /// What the system's own partition gets.
    pub bytes: u64,
}

/// Everything that goes when the device's own system is erased, as the
/// person was told it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whole {
    /// The device's own system in whole GB, where the storage was read;
    /// None: it was named without a size.
    pub ipados_gb: Option<u32>,
    /// Every partition after it that was named: name and whole GB. Where
    /// the storage wasn't read, none was.
    pub outside: Vec<(String, u32)>,
}

/// An agreement and the device it is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agreement {
    pub device: DeviceId,
    pub agreed: Agreed,
}

/// What the install may do to one device's storage: the one value the
/// install's worker is handed. It is bound to the device, to what goes
/// with the device's own system where that was approved, and to the
/// layout the writes are for, exactly as it was read. The worker holds its
/// own reading against it before it plans an erase and before it writes,
/// and refuses on its own where they differ; a flag never stands in for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub device: DeviceId,
    /// The device's own system goes, with exactly this: the worker reads
    /// the disk as all room only where its table is what was named.
    pub whole: Option<Whole>,
    /// The layout the install is prepared and written on, as the install
    /// system read it; None: nothing may be written yet.
    pub place: Option<Layout>,
}

/// What the helper on the device may change of its storage: the one value
/// the companion's worker is handed. A split erases whatever the layout
/// lists after the device's own system, so it is bound to the device and
/// to the layout it was confirmed on, exactly as it was shown; the worker
/// refuses where the device it is connected to or the layout it holds is
/// another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitApproval {
    pub device: DeviceId,
    /// The layout a split, a resize or a snapshot's removal was confirmed
    /// on. None: only a split that a restart interrupted may go on, which
    /// names the storage it was approved on itself.
    pub layout: Option<Layout>,
}

impl Whole {
    /// As named on a split screen: that reading is the helper's, which
    /// names partitions its own way, so they are named by size alone.
    pub fn by_size(layout: &Layout) -> Whole {
        Whole { ipados_gb: Some(layout.ipados_gb), outside: layout.outside.iter().map(|p| (String::new(), p.gb)).collect() }
    }

    /// Whether `layout` (a reading with the own system still there) is
    /// what was named: [`Agreed::holds`].
    pub fn holds(&self, layout: &Layout) -> bool {
        Agreed::Whole(self.clone()).holds(layout)
    }
}

impl Agreed {
    /// The place `layout` shows for the system, to agree on; None where it
    /// names none.
    pub fn place(layout: &Layout) -> Option<Agreed> {
        let goes = layout.goes?;
        let erased = layout.erased().iter().map(|p| (p.name.clone(), p.gb)).collect();
        Some(Agreed::As(Place { erased, ipados_gb: layout.ipados_gb, bytes: goes.bytes }))
    }

    /// Erasing the device's own system, as named from `layout` (the
    /// storage read while a Linux of ours runs), or without one.
    pub fn whole(layout: Option<&Layout>) -> Agreed {
        Agreed::Whole(Whole {
            ipados_gb: layout.map(|l| l.ipados_gb),
            outside: layout.map(|l| l.outside.iter().map(|p| (p.name.clone(), p.gb)).collect()).unwrap_or_default(),
        })
    }

    /// What an agreement to erase the own system names; None for any other.
    pub fn into_whole(self) -> Option<Whole> {
        match self {
            Agreed::Whole(named) => Some(named),
            _ => None,
        }
    }

    /// Whether `layout`, as the install system read it, is what was agreed
    /// on: the same things erased, each within a GB of its size, and
    /// nothing nobody named.
    pub fn holds(&self, layout: &Layout) -> bool {
        match self {
            Agreed::Beside => layout.erased().is_empty(),
            // The room as it was made: the own system at the size it was
            // resized to, and nothing that would go.
            Agreed::Made { ipados_gb, .. } if layout.erased().is_empty() => ipados_gb.abs_diff(layout.ipados_gb) <= 1,
            // Or the room itself, as a partition: a disk without free
            // space (LwVM) has the split leave one entry for the system,
            // empty, which the install replaces. It is the room where it
            // is all there is after the own system and has the room's
            // size: the system's own partition gets the room's bytes, less
            // at most a GB (the boot partition, 512 MiB, is carved from
            // the entry, and the entry is made of whole chunks), and never
            // more. The own system's size says nothing there: the install
            // system counts partitions with it that the split's reader
            // doesn't (iOS's System beside Data).
            Agreed::Made { room, .. } => match (layout.outside.as_slice(), layout.goes) {
                ([made], Some(Goes { bytes, replaces: Some(0), .. })) => bytes <= *room && room - bytes <= GB && u64::from(made.gb).abs_diff((room + GB / 2) / GB) <= 1,
                _ => false,
            },
            Agreed::As(then) => match Agreed::place(layout) {
                Some(Agreed::As(now)) => same(&then.erased, &now.erased) && then.ipados_gb.abs_diff(now.ipados_gb) <= 1 && then.bytes.abs_diff(now.bytes) <= 1_000_000_000,
                _ => false,
            },
            // The device's own system is still there to be the one named,
            // and after it exactly what was named: a partition nobody
            // named is nobody's to erase.
            Agreed::Whole(named) => {
                let outside: Vec<(String, u32)> = layout.outside.iter().map(|p| (p.name.clone(), p.gb)).collect();
                layout.total_gb > 0 && layout.ipados_gb > 0 && named.ipados_gb.is_none_or(|gb| gb.abs_diff(layout.ipados_gb) <= 1) && same(&named.outside, &outside)
            }
        }
    }
}

/// Whether `now` is what was named: the same things in the same order,
/// each within a GB of its size. (One named without a name, by another
/// reader of the disk, is named by its place and size.)
fn same(named: &[(String, u32)], now: &[(String, u32)]) -> bool {
    named.len() == now.len() && named.iter().zip(now).all(|(a, b)| (a.0.is_empty() || a.0 == b.0) && a.1.abs_diff(b.1) <= 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Partition;

    fn part(name: &str, gb: u32) -> Partition {
        Partition { name: name.into(), filesystem: "ext4".into(), gb }
    }

    fn layout(ipados_gb: u32, outside: Vec<Partition>, goes: Option<Goes>) -> Layout {
        Layout { total_gb: 128, ipados_gb, ipados_used_gb: 0, ipados_floor_gb: 0, exact: None, snapshot: None, outside, outside_bytes: 0, goes, stays: vec![] }
    }

    /// The storage read before is the one the install system reads: within a
    /// GB, since the two read it differently.
    #[test]
    fn what_was_agreed_holds_for_the_same_storage_only() {
        let goes = |bytes, replaces| Some(Goes { bytes, replaces, boot: Some(0) });
        let then = layout(96, vec![part("BOOT", 1), part("Debian", 31)], goes(31_000_000_000, Some(1)));
        let agreed = Agreed::place(&then).unwrap();
        assert!(agreed.holds(&then));
        assert!(agreed.holds(&layout(97, vec![part("BOOT", 1), part("Debian", 30)], goes(30_400_000_000, Some(1)))));
        assert!(!agreed.holds(&layout(64, vec![part("BOOT", 1), part("Debian", 63)], goes(63_000_000_000, Some(1)))));
        assert!(!agreed.holds(&layout(96, vec![part("BOOT", 1), part("Fedora", 31)], goes(31_000_000_000, Some(1)))));
        // The same partition, but the system would get another share of it.
        assert!(!agreed.holds(&layout(96, vec![part("BOOT", 1), part("Debian", 31)], goes(20_000_000_000, Some(1)))));
        // Nothing says where it goes: everything after iOS would go.
        assert!(!agreed.holds(&layout(96, vec![part("BOOT", 1), part("Debian", 31)], None)));
        assert!(Agreed::place(&layout(128, vec![], None)).is_none());
        // The room this run made: the own system at the size it was given.
        let made = Agreed::Made { ipados_gb: 64, room: 64 * GB };
        assert!(made.holds(&layout(64, vec![], None)) && made.holds(&layout(63, vec![], None)));
        assert!(!made.holds(&layout(96, vec![], None)), "another size than was made");
        assert!(!made.holds(&layout(64, vec![part("Debian", 64)], None)), "something would go");
        // The room left as one partition (LwVM), which the install
        // replaces: it has the room's size, less the boot partition and
        // the chunks' rounding at most. The own system reads larger there.
        let boot = 512 << 20;
        assert!(made.holds(&layout(66, vec![part("Linux", 64)], goes(64 * GB - boot, Some(0)))));
        assert!(made.holds(&layout(66, vec![part("Linux", 64)], goes(64 * GB - boot - (64 << 20), Some(0)))));
        assert!(made.holds(&layout(66, vec![part("Linux", 64)], Some(Goes { bytes: 64 * GB, replaces: Some(0), boot: None }))));
        assert!(!made.holds(&layout(66, vec![part("Linux", 64)], goes(64 * GB + 1, Some(0)))), "more than was made");
        assert!(!made.holds(&layout(66, vec![part("Linux", 62)], goes(62 * GB, Some(0)))), "less than was made");
        assert!(!made.holds(&layout(66, vec![part("Linux", 64), part("Data", 2)], goes(64 * GB - boot, Some(0)))), "one more");
        assert!(!made.holds(&layout(66, vec![part("BOOT", 1), part("Linux", 63)], goes(63 * GB, Some(1)))), "another boot partition");
        assert!(!made.holds(&layout(66, vec![part("Linux", 64)], goes(64 * GB - boot, None))), "kept, with the system beside it");
        // Beside: only where nothing is erased.
        assert!(!Agreed::Beside.holds(&then));
        assert!(Agreed::Beside.holds(&layout(96, vec![part("BOOT", 1), part("Debian", 31)], goes(31_000_000_000, None))));
        assert!(Agreed::Beside.holds(&layout(96, vec![], None)));
    }

    #[test]
    fn erasing_the_own_system_holds_for_what_was_named_and_nothing_more() {
        // Named without a reading: the own system alone.
        let unread = Agreed::whole(None);
        assert!(unread.holds(&layout(128, vec![], None)));
        assert!(unread.holds(&layout(64, vec![], None)), "whatever its size: none was named");
        assert!(!unread.holds(&layout(96, vec![part("Debian", 32)], None)), "a partition nobody named");
        assert!(!unread.holds(&layout(0, vec![], None)), "no own system left to be the one named");
        assert!(!unread.holds(&Layout { total_gb: 0, ..layout(0, vec![], None) }));
        // Named from a reading: that system at that size, those partitions.
        let read = Agreed::whole(Some(&layout(96, vec![part("BOOT", 1), part("Debian", 31)], None)));
        assert!(read.holds(&layout(96, vec![part("BOOT", 1), part("Debian", 31)], None)));
        assert!(read.holds(&layout(97, vec![part("BOOT", 1), part("Debian", 30)], None)));
        assert!(!read.holds(&layout(90, vec![part("BOOT", 1), part("Debian", 31)], None)), "another size");
        assert!(!read.holds(&layout(96, vec![part("BOOT", 1), part("Fedora", 31)], None)), "another partition");
        assert!(!read.holds(&layout(96, vec![part("BOOT", 1), part("Debian", 20), part("Data", 11)], None)), "one more");
        assert!(!read.holds(&layout(96, vec![part("BOOT", 1)], None)), "one less");
        assert!(!read.holds(&layout(96, vec![part("Debian", 31), part("BOOT", 1)], None)), "another order");
    }
}
