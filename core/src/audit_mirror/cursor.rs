//! Which `audit_log` rows the mirror still has to write: a pure record, with
//! no I/O and no clock of its own (every call is given `now`).
//!
//! ## Why one number is not enough (issue 1096)
//!
//! A row takes its id from the sequence when it is **inserted** and becomes
//! visible when its transaction **commits**. Two writers can therefore commit
//! in the opposite order of their ids:
//!
//! 1. transaction A inserts a row, gets id 7, and has more to do;
//! 2. transaction B inserts a row, gets id 8, and commits;
//! 3. the mirror reads "every id above 6", sees 8 and writes it;
//! 4. A commits. Its row has id 7.
//!
//! A mirror that remembers only "the highest id I wrote" (8) never asks for 7
//! again. So the cursor also remembers the ids it **passed over**: when it
//! writes 8 straight after 6, id 7 is recorded as *missing*, and the mirror
//! asks the table for the missing ids by name at every wake-up.
//!
//! ## Why a missing id is given up
//!
//! An id is also passed over for good when its transaction rolls back (a
//! sequence never hands a number out twice). The cursor cannot tell the two
//! cases apart, so it asks for a missing id for [`MISSING_WATCH`] and then
//! stops. ⚠️ That time is a judgement, not a proof: a transaction that keeps
//! an audit row uncommitted for longer, while later rows commit, is still
//! lost to the files (never to the table).
//!
//! ## Why the cursor can be rebuilt from the files (issue 1120)
//!
//! [`Cursor::resume`] takes the ids found at the end of the newest files
//! (`on_disk.rs`). The highest of them is where writing goes on; an id
//! absent between the lowest and the highest of them is watched as missing,
//! which is how a row that was uncommitted when the daemon stopped is still
//! found by the next one.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// The most ids watched as missing at one time. Past it the lowest are given
/// up first: the highest are the ones passed over most recently, so they are
/// the likeliest to belong to a transaction that is still open.
///
/// Also how far below the highest id on disk [`Cursor::resume`] looks.
pub(super) const MAX_MISSING: usize = 1024;

/// How long a passed-over id is asked for before it is taken to belong to a
/// transaction that rolled back. See the module text: a judgement.
pub(super) const MISSING_WATCH: Duration = Duration::from_secs(600);

/// The mirror's place in `audit_log`.
#[derive(Debug)]
pub(super) struct Cursor {
    /// The highest id written to a file; 0 before the first.
    max_id: i64,
    /// Ids below `max_id` that no file holds, each with the time the mirror
    /// first passed it over.
    missing: BTreeMap<i64, Instant>,
}

impl Cursor {
    /// The cursor of a mirror with no file to go on from: every row of the
    /// table is still to be written.
    pub(super) fn from_start() -> Cursor {
        Cursor { max_id: 0, missing: BTreeMap::new() }
    }

    /// The cursor of a mirror whose files already hold `on_disk` (the ids at
    /// the end of the newest files; see `on_disk.rs`).
    ///
    /// Ids below the lowest of `on_disk` are taken as written: the files
    /// before that point were not read, and nothing is known against them.
    pub(super) fn resume(on_disk: &BTreeSet<i64>, now: Instant) -> Cursor {
        let (Some(&lowest), Some(&highest)) = (on_disk.first(), on_disk.last()) else {
            return Cursor::from_start();
        };
        // Look back to the lowest id that was read, and never further than
        // the cap: the missing ids kept would be the highest ones anyway.
        let from = (lowest + 1).max(highest - MAX_MISSING as i64);
        let missing = (from..highest)
            .filter(|id| !on_disk.contains(id))
            .map(|id| (id, now))
            .collect();
        Cursor { max_id: highest, missing }
    }

    /// The highest id written; the next fetch asks for the ids above it.
    pub(super) fn max_id(&self) -> i64 {
        self.max_id
    }

    /// The ids passed over and still watched, lowest first.
    pub(super) fn missing(&self) -> Vec<i64> {
        self.missing.keys().copied().collect()
    }

    /// Is the row with this id still to be written? False for a row a file
    /// already holds, and for a passed-over id that was given up.
    pub(super) fn wants(&self, id: i64) -> bool {
        id > self.max_id || self.missing.contains_key(&id)
    }

    /// Record that the row with this id is in a file now. Every id between
    /// the old highest and a higher `id` becomes missing as of `now`.
    ///
    /// Returns how many ids were given up because more than [`MAX_MISSING`]
    /// would have been watched (0 in any ordinary run; the caller logs it).
    pub(super) fn wrote(&mut self, id: i64, now: Instant) -> usize {
        if id <= self.max_id {
            // A row that was passed over has turned up (or a row is reported
            // twice, which changes nothing).
            self.missing.remove(&id);
            return 0;
        }
        // Everything between the old highest id and this one was passed
        // over. Only the highest `MAX_MISSING` of those can be kept, so the
        // ones below are counted as given up without being walked: the
        // distance can be billions.
        let first_passed = self.max_id + 1;
        let first_kept = first_passed.max(id - MAX_MISSING as i64);
        let mut given_up = (first_kept - first_passed) as usize;
        self.missing.extend((first_kept..id).map(|passed| (passed, now)));
        while self.missing.len() > MAX_MISSING {
            self.missing.pop_first();
            given_up += 1;
        }
        self.max_id = id;
        given_up
    }

    /// Stop watching the ids that have been missing for [`MISSING_WATCH`].
    /// Returns how many were given up.
    pub(super) fn give_up_old(&mut self, now: Instant) -> usize {
        let before = self.missing.len();
        self.missing
            .retain(|_, since| now.saturating_duration_since(*since) < MISSING_WATCH);
        before - self.missing.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[i64]) -> BTreeSet<i64> {
        list.iter().copied().collect()
    }

    #[test]
    fn a_new_cursor_wants_every_row() {
        let c = Cursor::from_start();
        assert_eq!(c.max_id(), 0);
        assert!(c.missing().is_empty());
        assert!(c.wants(1));
        assert!(c.wants(900));
    }

    #[test]
    fn a_written_row_is_not_wanted_again() {
        let now = Instant::now();
        let mut c = Cursor::from_start();
        assert_eq!(c.wrote(1, now), 0);
        assert_eq!(c.wrote(2, now), 0);
        assert_eq!(c.max_id(), 2);
        assert!(!c.wants(1));
        assert!(!c.wants(2));
        assert!(c.wants(3));
    }

    /// Issue 1096: id 7 commits after id 8 was written.
    #[test]
    fn an_id_passed_over_is_missing_until_it_is_written() {
        let now = Instant::now();
        let mut c = Cursor::resume(&ids(&[6]), now);
        c.wrote(8, now);
        assert_eq!(c.missing(), vec![7]);
        assert!(c.wants(7), "the late row must still be written");

        c.wrote(7, now);
        assert!(c.missing().is_empty());
        assert!(!c.wants(7), "and only once");
        assert_eq!(c.max_id(), 8, "a late row does not move the highest id back");
    }

    #[test]
    fn a_missing_id_is_given_up_after_the_watch_and_not_before() {
        let t0 = Instant::now();
        let mut c = Cursor::resume(&ids(&[6]), t0);
        c.wrote(8, t0);

        assert_eq!(c.give_up_old(t0 + MISSING_WATCH - Duration::from_secs(1)), 0);
        assert_eq!(c.missing(), vec![7]);

        assert_eq!(c.give_up_old(t0 + MISSING_WATCH), 1);
        assert!(c.missing().is_empty());
        assert!(!c.wants(7), "a given-up id is not written if it turns up in a fetch");
    }

    #[test]
    fn each_missing_id_is_timed_from_when_it_was_passed_over() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(60);
        let mut c = Cursor::resume(&ids(&[6]), t0);
        c.wrote(8, t0); // 7 missing since t0
        c.wrote(10, later); // 9 missing since `later`

        assert_eq!(c.give_up_old(t0 + MISSING_WATCH), 1);
        assert_eq!(c.missing(), vec![9]);
    }

    #[test]
    fn no_more_than_the_cap_is_watched_and_the_highest_are_kept() {
        let now = Instant::now();
        let mut c = Cursor::resume(&ids(&[1]), now);
        // Ids 2 ..= cap + 11 are passed over: cap + 10 of them.
        let next = MAX_MISSING as i64 + 12;
        assert_eq!(c.wrote(next, now), 10, "the ten lowest are given up");
        let missing = c.missing();
        assert_eq!(missing.len(), MAX_MISSING);
        assert_eq!(missing.first(), Some(&12));
        assert_eq!(missing.last(), Some(&(next - 1)));
    }

    #[test]
    fn the_cap_holds_over_several_gaps() {
        let now = Instant::now();
        let mut c = Cursor::resume(&ids(&[1]), now);
        c.wrote(MAX_MISSING as i64 + 2, now); // exactly the cap is missing: 2 ..= cap + 1
        assert_eq!(c.missing().len(), MAX_MISSING);
        assert_eq!(c.wrote(MAX_MISSING as i64 + 5, now), 2, "two more missing, two given up");
        assert_eq!(c.missing().len(), MAX_MISSING);
        assert_eq!(c.missing().first(), Some(&4));
    }

    /// A table whose ids start far above the files' (or a first start against
    /// a table of millions) must not make the cursor walk the whole distance.
    #[test]
    fn a_jump_of_billions_is_recorded_at_once() {
        let now = Instant::now();
        let mut c = Cursor::from_start();
        let given_up = c.wrote(5_000_000_000, now);
        assert_eq!(given_up, 4_999_999_999 - MAX_MISSING);
        assert_eq!(c.missing().len(), MAX_MISSING);
        assert_eq!(c.max_id(), 5_000_000_000);
    }

    #[test]
    fn resume_goes_on_from_the_highest_id_on_disk() {
        let c = Cursor::resume(&ids(&[3, 4, 5]), Instant::now());
        assert_eq!(c.max_id(), 5);
        assert!(c.missing().is_empty());
        assert!(!c.wants(4));
        assert!(!c.wants(5));
        assert!(c.wants(6));
    }

    #[test]
    fn resume_watches_the_ids_the_end_of_the_files_does_not_hold() {
        let c = Cursor::resume(&ids(&[10, 12, 13, 15]), Instant::now());
        assert_eq!(c.max_id(), 15);
        assert_eq!(c.missing(), vec![11, 14]);
        assert!(!c.wants(9), "below what was read nothing is known: taken as written");
    }

    #[test]
    fn resume_from_no_ids_is_a_new_cursor() {
        let c = Cursor::resume(&BTreeSet::new(), Instant::now());
        assert_eq!(c.max_id(), 0);
        assert!(c.missing().is_empty());
        assert!(c.wants(1));
    }

    #[test]
    fn resume_looks_back_no_further_than_the_cap() {
        let c = Cursor::resume(&ids(&[1, 5000]), Instant::now());
        let missing = c.missing();
        assert_eq!(missing.len(), MAX_MISSING);
        assert_eq!(missing.first(), Some(&(5000 - MAX_MISSING as i64)));
        assert_eq!(missing.last(), Some(&4999));
    }
}
