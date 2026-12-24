//! What works in the background, and in which order.
//!
//! There are two lanes. Work that removes things goes one after the other, because the later one has to see what the
//! earlier one left. Work that only reads has a lane of its own beside it. So two things at most are at work at the
//! same time, however many were asked for: more would only make the disk jump around and the processor run hot.

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use super::Done;
use super::index::Index;
use super::junk::{Group, Progress};
use super::twins::Set;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// What a person chose.
    Clean,
    /// Only the safe things: from the tray, or because it was due.
    Quiet,
    EmptyBin,
    /// Files on their way to the Recycle Bin.
    Recycle,
    Index,
    Twins,
}
impl Kind {
    pub fn removes(self) -> bool {
        !matches!(self, Kind::Index | Kind::Twins)
    }
}

/// What came out of it.
pub enum Outcome {
    Cleaned(Done),
    /// Path and size of the files that were dealt with, and whether they are gone.
    Recycled(Vec<(String, u64, bool)>),
    Indexed(Box<Index>),
    Twins(Vec<Set>),
}

pub type Job = Box<dyn FnOnce(&Progress) -> Outcome + Send>;

pub struct Task {
    pub id: u64,
    pub kind: Kind,
    pub progress: Arc<Progress>,
    /// The entries of the clean-up list it takes care of.
    pub items: Vec<(Group, String)>,
    /// The files it takes care of.
    pub paths: Vec<String>,
    /// Gone as soon as it runs.
    job: Option<Job>,
}

impl Task {
    pub fn runs(&self) -> bool {
        self.job.is_none()
    }
    pub fn stopping(&self) -> bool {
        self.progress.stop.load(Relaxed)
    }
    /// How far it is, from 0 to 1. None while nobody can tell.
    pub fn part(&self) -> Option<f32> {
        let p = &self.progress;
        let total = p.total.load(Relaxed);
        let done = if matches!(self.kind, Kind::Clean | Kind::Quiet) { p.bytes.load(Relaxed) } else { p.done.load(Relaxed) };
        (self.runs() && total > 0).then(|| (done as f64 / total as f64).min(1.0) as f32)
    }
}

#[derive(Default)]
pub struct Queue {
    list: Vec<Task>,
    last: u64,
}

impl Queue {
    /// Puts work at the end of its lane. It begins with the next call of [`Queue::start`], if the lane is free.
    pub fn add(&mut self, kind: Kind, total: u64, items: Vec<(Group, String)>, paths: Vec<String>, job: Job) -> u64 {
        self.last += 1;
        let progress = Arc::new(Progress::default());
        progress.total.store(total, Relaxed);
        self.list.push(Task { id: self.last, kind, progress, items, paths, job: Some(job) });
        self.last
    }
    /// Hands out what may begin now.
    pub fn start(&mut self) -> Vec<(u64, Arc<Progress>, Job)> {
        let mut out = vec![];
        for lane in [true, false] {
            if self.list.iter().any(|t| t.kind.removes() == lane && t.runs()) {
                continue;
            }
            if let Some(t) = self.list.iter_mut().find(|t| t.kind.removes() == lane)
                && let Some(j) = t.job.take()
            {
                out.push((t.id, t.progress.clone(), j));
            }
        }
        out
    }
    /// Takes finished work off the list. None when it was given up in the meantime and nobody waits for it.
    pub fn finish(&mut self, id: u64) -> Option<Task> {
        self.list.iter().position(|t| t.id == id).map(|i| self.list.remove(i))
    }
    /// What waits is dropped, and so is reading, whose half a result is of no use. Work that removes things is asked
    /// to stop and still reports what it did.
    pub fn stop(&mut self, id: u64) {
        let Some(i) = self.list.iter().position(|t| t.id == id) else { return };
        self.list[i].progress.stop.store(true, Relaxed);
        if !self.list[i].runs() || !self.list[i].kind.removes() {
            self.list.remove(i);
        }
    }
    pub fn stop_all(&mut self, which: impl Fn(Kind) -> bool) {
        let ids: Vec<u64> = self.list.iter().filter(|t| which(t.kind)).map(|t| t.id).collect();
        ids.into_iter().for_each(|i| self.stop(i));
    }
    pub fn all(&self) -> &[Task] {
        &self.list
    }
    pub fn get(&self, id: u64) -> Option<&Task> {
        self.list.iter().find(|t| t.id == id)
    }
    pub fn of(&self, kind: Kind) -> Option<&Task> {
        self.list.iter().find(|t| t.kind == kind)
    }
    /// Whether anything is being removed or waits for it.
    pub fn removing(&self) -> bool {
        self.list.iter().any(|t| t.kind.removes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(q: &mut Queue, k: Kind) -> u64 {
        q.add(k, 100, vec![], vec![], Box::new(|_| Outcome::Cleaned(Done::default())))
    }
    fn begun(q: &mut Queue) -> Vec<u64> {
        q.start().iter().map(|s| s.0).collect()
    }

    #[test]
    fn removing_goes_in_order_and_reading_beside_it() {
        let mut q = Queue::default();
        let (a, b, c, d) = (add(&mut q, Kind::Clean), add(&mut q, Kind::Recycle), add(&mut q, Kind::Index), add(&mut q, Kind::Twins));
        assert_eq!(begun(&mut q), [a, c]);
        assert!(begun(&mut q).is_empty(), "both lanes are taken");
        assert!(q.finish(a).is_some());
        assert_eq!(begun(&mut q), [b]);
        assert!(q.finish(c).is_some());
        assert_eq!(begun(&mut q), [d]);
    }
    #[test]
    fn stopping() {
        let mut q = Queue::default();
        let (a, b, c) = (add(&mut q, Kind::Clean), add(&mut q, Kind::EmptyBin), add(&mut q, Kind::Index));
        q.start();
        q.stop(b);
        assert!(q.get(b).is_none(), "what only waited never begins");
        q.stop(a);
        assert!(q.get(a).is_some_and(|t| t.stopping()), "it still has to say what it removed");
        let p = q.get(c).unwrap().progress.clone();
        q.stop(c);
        assert!(p.stop.load(Relaxed) && q.finish(c).is_none(), "a late result finds nobody");
    }
    #[test]
    fn progress_is_known_only_while_it_runs() {
        let mut q = Queue::default();
        let (a, b) = (add(&mut q, Kind::Clean), add(&mut q, Kind::Recycle));
        q.start();
        q.get(a).unwrap().progress.bytes.store(250, Relaxed);
        assert_eq!((q.get(a).unwrap().part(), q.get(b).unwrap().part()), (Some(1.0), None));
    }
}
