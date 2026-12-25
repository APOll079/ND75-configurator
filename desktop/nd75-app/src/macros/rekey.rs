//! Writing the macros takes the keys that play them along. A key stores only a
//! macro's number, so deleting or moving a macro would leave its keys playing
//! another one. Those keys are cleared first, then the macros are written,
//! then the keys get their new numbers: between any two writes a key plays its
//! own macro or none.

use super::Macro;
use nd75_data::fn_defaults::is_fn_locked;
use nd75_protocol::keymap::{patch_slot, read_slot_bytes, Layer9};
use nd75_protocol::macros::{decode_macros, encode_macros, MacroStep, RunMode, MAX_PACKETS};
use nd75_protocol::{Layer, Nd75Device};
use std::path::PathBuf;

/// The layers of the keys that play macros.
const LAYERS: [Layer; 2] = [Layer::Base, Layer::Fn];

pub type Table = Vec<Vec<MacroStep>>;

/// A key that should play macro `n` of the list once it is written.
pub type Bind = (Layer, usize, usize);

pub struct Job {
    /// What to write, with each macro's run mode for its keys.
    pub list: Vec<Macro>,
    /// The list has been on a keyboard, so a number nothing here claims is a
    /// deleted macro and not just one this app never knew.
    pub synced: bool,
    /// After a write that failed: what the key numbers refer to, as the
    /// keyboard's own macros may be half written.
    pub old: Option<Table>,
    /// A key picked in Keymap for a macro that wasn't on the keyboard yet.
    pub bind: Option<Bind>,
}

impl Job {
    pub fn steps(&self) -> Table {
        self.list.iter().map(|m| m.steps.clone()).collect()
    }
}

#[derive(Debug, Default)]
pub struct Outcome {
    /// Keys given another number, run mode or binding.
    pub keys: usize,
    pub error: Option<String>,
    /// The macro write was begun, so the keys that are left refer to the
    /// new numbers.
    pub started: bool,
    /// Cleared keys that still have to get their macro.
    pub waiting: Vec<Bind>,
}

/// Where each macro on the keyboard went: `None` for a deleted one. Same
/// steps at the same number first, then the same steps anywhere, then the
/// number the list remembers (an edited macro).
pub fn renumber(old: &[Vec<MacroStep>], new: &[Macro], synced: bool) -> Vec<Option<usize>> {
    let mut to = vec![None; old.len()];
    let mut taken = vec![false; new.len()];
    let was = |j: usize, i: usize| new[j].slot == Some(i as u8);
    for pass in 0..3 {
        for i in 0..old.len() {
            if to[i].is_some() {
                continue;
            }
            let fits = |j: &usize| {
                let j = *j;
                !taken[j]
                    && match pass {
                        0 => was(j, i) && new[j].steps == old[i],
                        1 => new[j].steps == old[i],
                        _ => was(j, i),
                    }
            };
            // Of equal ones, the one already at this number.
            let found = Some(i)
                .filter(|j| *j < new.len() && fits(j))
                .or_else(|| (0..new.len()).find(fits));
            if let Some(j) = found {
                to[i] = Some(j);
                taken[j] = true;
            }
        }
    }
    if !synced {
        for i in 0..old.len().min(new.len()) {
            if to[i].is_none() && !taken[i] {
                to[i] = Some(i);
                taken[i] = true;
            }
        }
    }
    to
}

fn entry(list: &[Macro], n: usize) -> [u8; 4] {
    let m = &list[n];
    let count = if m.mode == RunMode::PlayTimes {
        m.count
    } else {
        0
    };
    [6, n as u8, m.mode as u8, count]
}

/// What happens to one layer's keys, before and after the macro write.
#[derive(Default)]
struct Keys {
    clear: Vec<(usize, [u8; 4])>,
    set: Vec<(usize, [u8; 4])>,
}

fn plan(layer: Layer, raw: &Layer9, old: Option<&Table>, job: &Job) -> Keys {
    let mut keys = Keys::default();
    let len = job.list.len();
    let to = old.map(|old| renumber(old, &job.list, job.synced));
    let waiting = |slot: usize| {
        job.list.iter().position(|m| {
            m.waiting
                .iter()
                .any(|(f, s)| *f == (layer == Layer::Fn) && usize::from(*s) == slot)
        })
    };
    // The last slot holds the end marker.
    for slot in 0..143 {
        if layer == Layer::Fn && is_fn_locked(slot) {
            continue;
        }
        let now = read_slot_bytes(raw, slot);
        let picked = job
            .bind
            .filter(|b| b.0 == layer && b.1 == slot && b.2 < len)
            .map(|b| b.2);
        if let Some(n) = picked {
            // Whatever it plays now mustn't turn into something else.
            if now[0] == 6 && usize::from(now[1]) != n {
                keys.clear.push((slot, [0; 4]));
            }
            keys.set.push((slot, entry(&job.list, n)));
        } else if now[0] == 6 {
            let n = usize::from(now[1]);
            let new = match &to {
                Some(to) if n < to.len() => to[n],
                // No macro behind it on the keyboard: it keeps its number if
                // the list has one there.
                _ => (n < len).then_some(n),
            };
            match new {
                Some(j) => {
                    if j != n {
                        keys.clear.push((slot, [0; 4]));
                    }
                    if entry(&job.list, j) != now {
                        keys.set.push((slot, entry(&job.list, j)));
                    }
                }
                None => keys.clear.push((slot, [0; 4])),
            }
        } else if now == [0; 4] {
            if let Some(n) = waiting(slot) {
                keys.set.push((slot, entry(&job.list, n)));
            }
        }
    }
    keys
}

/// Writes the macros and brings the keys along.
pub fn write(
    d: &mut Nd75Device,
    job: &Job,
    backup: &dyn Fn(&Layer9, &Layer9) -> std::io::Result<PathBuf>,
) -> Outcome {
    let mut out = Outcome::default();
    out.error = run(d, job, backup, &mut out).err();
    out
}

fn run(
    d: &mut Nd75Device,
    job: &Job,
    backup: &dyn Fn(&Layer9, &Layer9) -> std::io::Result<PathBuf>,
    out: &mut Outcome,
) -> Result<(), String> {
    let e = |e: nd75_protocol::Error| e.to_string();
    let steps = job.steps();
    let packets = encode_macros(&steps).map_err(|x| x.to_string())?;
    debug_assert!(packets.len() <= MAX_PACKETS);
    // Before anything is cleared.
    if d.is_radio() && !nd75_protocol::dongle::macros_fit(&packets) {
        return Err(nd75_protocol::device::MSG_RADIO_MACROS.into());
    }
    let held: Option<Table> = d.read_macros().ok().and_then(|p| decode_macros(&p).ok());
    let old = job.old.clone().or_else(|| held.clone());
    let layers: Result<Vec<Layer9>, _> = LAYERS.iter().map(|l| d.read_keymap_raw(*l)).collect();
    let layers = match layers {
        Ok(l) => l,
        // Over 2.4G with no saved copy of the keys: fine as long as no
        // macro changes its number.
        Err(x) => {
            let stays = old.as_ref().is_none_or(|o| {
                let to = renumber(o, &job.list, job.synced);
                to.iter().enumerate().all(|(i, j)| *j == Some(i))
            });
            if job.bind.is_some() || !stays {
                return Err(format!(
                    "Nothing was written: the keys that play macros couldn't be read ({x})."
                ));
            }
            out.started = true;
            return d.write_macros(&packets).map_err(e);
        }
    };
    let keys: Vec<Keys> = LAYERS
        .iter()
        .zip(&layers)
        .map(|(l, raw)| plan(*l, raw, old.as_ref(), job))
        .collect();
    // Keys that are cleared on the way but get a macro at the end.
    let waiting: Vec<Bind> = LAYERS
        .iter()
        .zip(&keys)
        .flat_map(|(l, k)| {
            k.set
                .iter()
                .filter(|(slot, _)| {
                    k.clear.iter().any(|c| c.0 == *slot)
                        || read_slot_bytes(&layers[(*l == Layer::Fn) as usize], *slot) == [0; 4]
                })
                .map(move |(slot, b)| (*l, *slot, usize::from(b[1])))
        })
        .collect();
    if keys
        .iter()
        .any(|k| !k.clear.is_empty() || !k.set.is_empty())
    {
        backup(&layers[0], &layers[1])
            .map_err(|x| format!("Nothing was written: couldn't back up the keys first ({x})."))?;
    }
    out.waiting = waiting;
    let mut now = layers.clone();
    let mut change = |d: &mut Nd75Device, i: usize, patches: &[(usize, [u8; 4])]| {
        if patches.is_empty() {
            return Ok(());
        }
        let target = patches
            .iter()
            .fold(now[i], |acc, (s, b)| patch_slot(&acc, *s, *b));
        let change = crate::worker::Change::Slots(patches.to_vec());
        let w = crate::worker::write(d, LAYERS[i], &now[i], change, &|_| {})?;
        now[i] = *w.after;
        if now[i] != target {
            return Err("The keys read back differently.".to_owned());
        }
        Ok(())
    };
    for (i, k) in keys.iter().enumerate() {
        change(d, i, &k.clear)?;
    }
    if held.as_ref() != Some(&steps) {
        out.started = true;
        d.write_macros(&packets).map_err(e)?;
    }
    out.started = true;
    for (i, k) in keys.iter().enumerate() {
        change(d, i, &k.set)?;
    }
    let changed = |k: &Keys| {
        let only_cleared = k.clear.iter().filter(|c| !k.set.iter().any(|s| s.0 == c.0));
        k.set.len() + only_cleared.count()
    };
    out.keys = keys.iter().map(changed).sum();
    out.waiting.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_protocol::commands::write_keymap_op;
    use nd75_protocol::fake::{FakeNd75, FakeState, Fault};
    use nd75_protocol::macros::StepKind;
    use std::sync::{Arc, Mutex};

    /// A macro that types one key, so it can be told from the others.
    fn typing(usage: u8, slot: Option<u8>) -> Macro {
        let step = |down| MacroStep {
            usage,
            down,
            delay: 2,
            kind: StepKind::Key,
        };
        Macro {
            name: format!("types {usage}"),
            steps: vec![step(true), step(false)],
            mode: RunMode::PlayOnce,
            count: 1,
            slot,
            waiting: Vec::new(),
        }
    }

    /// Macros typing 4, 5 and 6, as written.
    fn abc() -> Vec<Macro> {
        (0..3).map(|i| typing(4 + i, Some(i))).collect()
    }

    fn job(list: Vec<Macro>) -> Job {
        Job {
            list,
            synced: true,
            old: None,
            bind: None,
        }
    }

    fn no_backup() -> impl Fn(&Layer9, &Layer9) -> std::io::Result<PathBuf> {
        |_, _| Ok(PathBuf::new())
    }

    /// Keys 65, 66 and 67 play A, B and C; Fn + 66 plays C too.
    const KEYS: [(Layer, usize, u8); 4] = [
        (Layer::Base, 65, 0),
        (Layer::Base, 66, 1),
        (Layer::Base, 67, 2),
        (Layer::Fn, 66, 2),
    ];

    fn keyboard() -> (Nd75Device, Arc<Mutex<FakeState>>) {
        let (c, s, state) = FakeNd75::new();
        let mut d = Nd75Device::new(c, Some(s));
        let out = write(&mut d, &job(abc()), &no_backup());
        assert_eq!(out.error, None);
        for layer in LAYERS {
            let mut l = d.read_keymap_raw(layer).unwrap();
            for (_, slot, n) in KEYS.iter().filter(|k| k.0 == layer) {
                l = patch_slot(&l, *slot, [6, *n, 0, 0]);
            }
            d.write_keymap_raw(layer, &l).unwrap();
        }
        (d, state)
    }

    /// What each of [`KEYS`] plays now: the key the macro types, or nothing.
    fn plays(state: &Arc<Mutex<FakeState>>) -> Vec<Option<u8>> {
        let s = state.lock().unwrap();
        let table = decode_macros(&s.macros).unwrap_or_default();
        KEYS.iter()
            .map(|(layer, slot, _)| {
                let l = match layer {
                    Layer::Base => &s.base,
                    Layer::Fn => &s.fn_layer,
                };
                let b = read_slot_bytes(l, *slot);
                if b[0] != 6 {
                    return None;
                }
                // A number with no macro behind it would be a fault too.
                Some(table.get(usize::from(b[1])).map_or(0, |m| m[0].usage))
            })
            .collect()
    }

    #[test]
    fn renumbering_follows_deletes_edits_and_undo() {
        let old: Table = abc().iter().map(|m| m.steps.clone()).collect();
        let [a, b, c] = <[Macro; 3]>::try_from(abc()).ok().unwrap();
        assert_eq!(
            renumber(&old, &[b.clone(), c.clone()], true),
            [None, Some(0), Some(1)]
        );
        // Deleted and replaced by a new one in its place.
        let d = typing(9, None);
        assert_eq!(
            renumber(&old, &[a.clone(), d.clone(), c.clone()], true),
            [Some(0), None, Some(2)]
        );
        // An edited macro keeps its keys, also after one before it went.
        let mut edited = c.clone();
        edited.steps[0].delay = 50;
        assert_eq!(
            renumber(&old, &[b.clone(), edited], true),
            [None, Some(0), Some(1)]
        );
        // Two alike stay where they are.
        let twins = [typing(4, Some(0)), typing(4, Some(1))];
        let t: Table = twins.iter().map(|m| m.steps.clone()).collect();
        assert_eq!(renumber(&t, &twins, true), [Some(0), Some(1)]);
        // A list that was never on a keyboard: the numbers stay.
        let new = [typing(9, None), typing(10, None)];
        assert_eq!(renumber(&old, &new, false), [Some(0), Some(1), None]);
        let _ = (a, b);
    }

    #[test]
    fn deleting_a_macro_takes_its_keys_along() {
        let (mut d, state) = keyboard();
        let list: Vec<Macro> = abc().split_off(1);
        let out = write(&mut d, &job(list), &no_backup());
        assert_eq!(out.error, None);
        assert_eq!(out.keys, 4);
        assert_eq!(plays(&state), [None, Some(5), Some(6), Some(6)]);
        assert!(state.lock().unwrap().violations.is_empty());
    }

    #[test]
    fn a_new_run_mode_reaches_the_keys() {
        let (mut d, state) = keyboard();
        let mut list = abc();
        list[2].mode = RunMode::PlayTimes;
        list[2].count = 3;
        assert_eq!(write(&mut d, &job(list), &no_backup()).error, None);
        let s = state.lock().unwrap();
        assert_eq!(read_slot_bytes(&s.base, 67), [6, 2, 1, 3]);
        assert_eq!(read_slot_bytes(&s.fn_layer, 66), [6, 2, 1, 3]);
    }

    #[test]
    fn a_picked_key_gets_its_macro_after_the_macros() {
        let (mut d, state) = keyboard();
        let mut list = abc();
        list.push(typing(7, None));
        let mut j = job(list);
        j.bind = Some((Layer::Base, 70, 3));
        assert_eq!(write(&mut d, &j, &no_backup()).error, None);
        assert_eq!(
            read_slot_bytes(&state.lock().unwrap().base, 70),
            [6, 3, 0, 0]
        );
    }

    /// Whatever write fails, no key plays another key's macro, and writing
    /// again brings every key to the right one.
    #[test]
    fn a_failed_write_never_leaves_a_key_on_the_wrong_macro() {
        let fn_op = write_keymap_op(Layer::Fn);
        let base_op = write_keymap_op(Layer::Base);
        // On every try.
        let lost = |op: u8| vec![Fault::Command(op); 3];
        // A data packet lost on every try of the first keymap write.
        let half = vec![Fault::Data(1); 3];
        let cases = [
            lost(base_op),
            lost(fn_op),
            lost(nd75_protocol::commands::op::WRITE_MACROS),
            half,
        ];
        // Each waits out many timeouts: side by side.
        std::thread::scope(|s| {
            for faults in cases {
                s.spawn(move || fails_then_works(faults));
            }
        });
    }

    fn fails_then_works(faults: Vec<Fault>) {
        let (mut d, state) = keyboard();
        let list: Vec<Macro> = abc().split_off(1);
        state.lock().unwrap().faults = faults.clone().into();
        let mut j = job(list.clone());
        let out = write(&mut d, &j, &no_backup());
        let right = [None, Some(5), Some(6), Some(6)];
        assert!(out.error.is_some(), "{faults:?}");
        for (got, want) in plays(&state).iter().zip(right) {
            // Still the old macro, the new one, or none.
            if let (Some(g), Some(w)) = (got, want) {
                assert_eq!(*g, w, "{faults:?}");
            }
        }
        state.lock().unwrap().faults.clear();
        // As the Macros tab does before writing again.
        for (layer, slot, n) in &out.waiting {
            j.list[*n].waiting.push((*layer == Layer::Fn, *slot as u8));
        }
        if out.started {
            j.old = Some(j.steps());
            for (i, m) in j.list.iter_mut().enumerate() {
                m.slot = Some(i as u8);
            }
        }
        let again = write(&mut d, &j, &no_backup());
        assert_eq!(again.error, None, "{faults:?}");
        // A layer lost halfway reads as factory keys: those keys are
        // stock, not wrong.
        for (got, want) in plays(&state).iter().zip(right) {
            if let Some(g) = got {
                assert_eq!(Some(*g), want, "{faults:?}");
            }
        }
        if !faults.contains(&Fault::Data(1)) {
            assert_eq!(plays(&state), right, "{faults:?}");
        }
    }
}
