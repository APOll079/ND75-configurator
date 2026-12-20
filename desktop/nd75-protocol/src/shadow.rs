//! A saved copy of the keyboard's pages. The 2.4G radio can't read the
//! keyboard (only device info and battery), so the app keeps the last pages it
//! read or wrote over USB, and over 2.4G reads come from here. Writes over
//! 2.4G update it too. Keyed by the USB *read* opcode of the page.
use crate::Packet;
use std::collections::BTreeMap;
use std::path::PathBuf;

const MAGIC: &[u8; 8] = b"ND75SHD1";

#[derive(Default)]
pub struct Shadow {
    path: Option<PathBuf>,
    pages: BTreeMap<u8, Vec<Packet>>,
}

impl Shadow {
    /// Loads the file if there is one; a missing or damaged file is empty.
    pub fn load(path: PathBuf) -> Self {
        let pages = std::fs::read(&path)
            .ok()
            .and_then(|b| parse(&b))
            .unwrap_or_default();
        Self {
            path: Some(path),
            pages,
        }
    }

    pub fn get(&self, id: u8) -> Option<&[Packet]> {
        self.pages.get(&id).map(Vec::as_slice)
    }

    /// Remember a page and write the file (best effort: a failed save only
    /// means 2.4G has an older copy next time).
    pub fn set(&mut self, id: u8, packets: &[Packet]) {
        if self.pages.get(&id).map(Vec::as_slice) == Some(packets) {
            return;
        }
        self.pages.insert(id, packets.to_vec());
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, encode(&self.pages)).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

fn encode(pages: &BTreeMap<u8, Vec<Packet>>) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for (id, packets) in pages {
        out.push(*id);
        out.push(packets.len().min(255) as u8);
        for p in packets.iter().take(255) {
            out.extend_from_slice(p);
        }
    }
    out
}

fn parse(b: &[u8]) -> Option<BTreeMap<u8, Vec<Packet>>> {
    let mut b = b.strip_prefix(MAGIC.as_slice())?;
    let mut pages = BTreeMap::new();
    while !b.is_empty() {
        let (&id, rest) = b.split_first()?;
        let (&n, rest) = rest.split_first()?;
        let n = usize::from(n);
        if rest.len() < n * 64 {
            return None;
        }
        let (body, rest) = rest.split_at(n * 64);
        pages.insert(
            id,
            body.chunks_exact(64)
                .map(|c| <Packet>::try_from(c).unwrap_or([0; 64]))
                .collect(),
        );
        b = rest;
    }
    Some(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_damage() {
        let dir = std::env::temp_dir().join(format!("nd75-shadow-{}", std::process::id()));
        let path = dir.join("s.bin");
        let mut s = Shadow::load(path.clone());
        assert!(s.get(0x10).is_none());
        let mut p = [0u8; 64];
        p[0] = 7;
        s.set(0x10, &[p, p]);
        s.set(0x16, &[p]);
        let again = Shadow::load(path.clone());
        assert_eq!(again.get(0x10).unwrap().len(), 2);
        assert_eq!(again.get(0x16).unwrap()[0][0], 7);
        std::fs::write(&path, b"junk").unwrap();
        assert!(Shadow::load(path).get(0x10).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
