//! What a frame consists of, and what is different from the one before. Only that part of the window is painted again.

/// Left, top, right and bottom in pixels.
pub type Area = [i32; 4];

/// A fast hash for keys that live for a few frames.
#[derive(Default, Clone, Copy)]
pub struct Quick(u64);

impl Quick {
    pub fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517C_C1B7_2722_0A95);
    }
    pub fn floats(&mut self, v: &[f32]) {
        v.iter().for_each(|f| self.add(f.to_bits() as u64));
    }
}
impl std::hash::Hasher for Quick {
    fn write(&mut self, b: &[u8]) {
        for c in b.chunks(8) {
            let mut w = [0; 8];
            w[..c.len()].copy_from_slice(c);
            self.add(u64::from_le_bytes(w) ^ (c.len() as u64) << 56);
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    fn write_u32(&mut self, v: u32) {
        self.add(v as u64);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 29
    }
}
pub type Fast = std::hash::BuildHasherDefault<Quick>;

pub fn empty(a: Area) -> bool {
    a[2] <= a[0] || a[3] <= a[1]
}
pub fn common(a: Area, b: Area) -> Area {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}
pub fn hull(a: Area, b: Area) -> Area {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}
fn pixels(a: Area) -> i64 {
    (a[2] - a[0]).max(0) as i64 * (a[3] - a[1]).max(0) as i64
}

/// Adds an area to a few that do not overlap. Close ones become one, because every area costs a pass over the frame.
pub fn join(list: &mut Vec<Area>, mut a: Area) {
    const MOST: usize = 4;
    if empty(a) {
        return;
    }
    while let Some(i) = list.iter().position(|b| !empty(common(*b, a)) || pixels(hull(*b, a)) <= (pixels(*b) + pixels(a)) * 5 / 4) {
        a = hull(list.swap_remove(i), a);
    }
    list.push(a);
    if list.len() > MOST {
        let mut best = (i64::MAX, 0, 1);
        for i in 0..list.len() {
            for j in 0..i {
                best = best.min((pixels(hull(list[i], list[j])) - pixels(list[i]) - pixels(list[j]), j, i));
            }
        }
        let b = list.swap_remove(best.2);
        let a = list.swap_remove(best.1);
        join(list, hull(a, b));
    }
}

/// Where two frames differ. A frame is a list of keys, one for each thing drawn, and the area each covers.
pub fn changed(old: &[(u64, Area)], new: &[(u64, Area)]) -> Vec<Area> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[head..], &new[head..]);
    let tail = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[..old.len() - tail], &new[..new.len() - tail]);
    let mut out = vec![];
    if old.is_empty() && new.is_empty() {
        return out;
    }
    let mut left: std::collections::HashMap<u64, i32, Fast> = Default::default();
    old.iter().for_each(|m| *left.entry(m.0).or_default() += 1);
    for m in new {
        match left.get_mut(&m.0) {
            Some(n) if *n > 0 => *n -= 1,
            _ => join(&mut out, m.1),
        }
    }
    for m in old {
        if let Some(n) = left.get_mut(&m.0).filter(|n| **n > 0) {
            *n -= 1;
            join(&mut out, m.1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_differs_is_painted() {
        let a = [(1, [0, 0, 10, 10]), (2, [20, 0, 30, 10]), (3, [400, 400, 500, 500])];
        assert!(changed(&a, &a).is_empty());
        // Moved, gone and new things count with their old and their new place.
        let mut b = a;
        b[1] = (9, [22, 0, 32, 10]);
        assert_eq!(changed(&a, &b), [[20, 0, 32, 10]]);
        assert_eq!(changed(&a, &a[..2]), [[400, 400, 500, 500]]);
        assert_eq!(changed(&[], &a[..1]), [[0, 0, 10, 10]]);
        // The same thing twice is not the same as once.
        assert_eq!(changed(&a[..1], &[a[0], a[0]]), [[0, 0, 10, 10]]);
    }
    #[test]
    fn areas_stay_few_and_cover_everything() {
        let all: Vec<Area> = (0..40).map(|i| [i * 97 % 900, i * 61 % 700, i * 97 % 900 + 20, i * 61 % 700 + 12]).collect();
        let mut l = vec![];
        all.iter().for_each(|a| join(&mut l, *a));
        assert!(l.len() <= 4);
        assert!(all.iter().all(|a| l.iter().any(|b| common(*a, *b) == *a)));
        assert!((0..l.len()).all(|i| (0..i).all(|j| empty(common(l[i], l[j])))));
    }
}
