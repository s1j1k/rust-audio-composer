//! Just enough of the SFZ format to pick samples out of an instrument: regions with
//! their sample file, key range / key centre and velocity range, with opcodes inherited
//! from `<control>`, `<global>`, `<master>` and `<group>` headers.
//!
//! Used to install sound packs from SFZ instruments (FreePats): each played note keeps
//! one sample per key centre (the layer that answers velocity 100, first round-robin),
//! and drum kits take the sample for a given key.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// Sample path relative to the .sfz file (with `default_path` applied, `/` separators).
    pub sample: String,
    pub lokey: u8,
    pub hikey: u8,
    pub keycenter: u8,
    pub lovel: u8,
    pub hivel: u8,
    /// First of its round-robin set (`seq_position` 1, or the `lorand` 0 slice).
    pub first_variation: bool,
    /// `trigger=release` regions play on key-up (release noises): never used here.
    pub on_release: bool,
}

/// Parse a MIDI note number or a note name (`c4` = 60, `f#3`, `eb2`).
pub fn parse_key(v: &str) -> Option<u8> {
    let v = v.trim();
    if let Ok(n) = v.parse::<i32>() {
        return (0..=127).contains(&n).then_some(n as u8);
    }
    let lower = v.to_ascii_lowercase();
    let mut chars = lower.chars().peekable();
    let base = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let mut semis = base;
    match chars.peek() {
        Some('#') => {
            semis += 1;
            chars.next();
        }
        Some('b') => {
            semis -= 1;
            chars.next();
        }
        _ => {}
    }
    let octave: i32 = chars.collect::<String>().parse().ok()?;
    let n = (octave + 1) * 12 + semis;
    (0..=127).contains(&n).then_some(n as u8)
}

fn opcodes(text: &str, into: &mut HashMap<String, String>) {
    // Values may contain spaces (sample paths), so a value runs until the next
    // `name=` token.
    let mut key: Option<String> = None;
    let mut val = String::new();
    for tok in text.split_whitespace() {
        let is_op = tok
            .split_once('=')
            .map(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(false);
        if is_op {
            if let Some(k) = key.take() {
                into.insert(k, val.trim().to_string());
            }
            let (k, v) = tok.split_once('=').unwrap_or((tok, ""));
            key = Some(k.to_string());
            val = v.to_string();
        } else if key.is_some() {
            val.push(' ');
            val.push_str(tok);
        }
    }
    if let Some(k) = key {
        into.insert(k, val.trim().to_string());
    }
}

/// Every region of an SFZ file, with inherited opcodes resolved.
pub fn parse(text: &str) -> Vec<Region> {
    #[derive(PartialEq, Clone, Copy)]
    enum Level {
        None,
        Control,
        Global,
        Master,
        Group,
        Region,
    }
    let mut control = HashMap::new();
    let mut global = HashMap::new();
    let mut master = HashMap::new();
    let mut group = HashMap::new();
    let mut regions: Vec<HashMap<String, String>> = Vec::new();
    let mut level = Level::None;

    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or("");
        let mut rest = line;
        while !rest.trim().is_empty() {
            // Text up to the next header belongs to the current level.
            let (before, header, after) = match rest.find('<') {
                Some(i) => match rest[i..].find('>') {
                    Some(j) => (&rest[..i], Some(&rest[i + 1..i + j]), &rest[i + j + 1..]),
                    None => (rest, None, ""),
                },
                None => (rest, None, ""),
            };
            let target = match level {
                Level::Control => Some(&mut control),
                Level::Global => Some(&mut global),
                Level::Master => Some(&mut master),
                Level::Group => Some(&mut group),
                Level::Region => regions.last_mut(),
                Level::None => None,
            };
            if let Some(t) = target {
                opcodes(before, t);
            }
            match header {
                Some("control") => {
                    control.clear();
                    level = Level::Control;
                }
                Some("global") => {
                    global.clear();
                    master.clear();
                    group.clear();
                    level = Level::Global;
                }
                Some("master") => {
                    master.clear();
                    group.clear();
                    level = Level::Master;
                }
                Some("group") => {
                    group.clear();
                    level = Level::Group;
                }
                Some("region") => {
                    let mut r = HashMap::new();
                    for m in [&global, &master, &group] {
                        for (k, v) in m.iter() {
                            r.insert(k.clone(), v.clone());
                        }
                    }
                    regions.push(r);
                    level = Level::Region;
                }
                Some(_) => level = Level::None, // <curve>, <effect>, …
                None => {}
            }
            rest = after;
        }
    }

    let default_path = control.get("default_path").cloned().unwrap_or_default();
    regions
        .into_iter()
        .filter_map(|r| {
            let sample = r.get("sample")?.replace('\\', "/");
            let key = r.get("key").and_then(|k| parse_key(k));
            let lokey = r.get("lokey").and_then(|k| parse_key(k)).or(key).unwrap_or(0);
            let hikey = r.get("hikey").and_then(|k| parse_key(k)).or(key).unwrap_or(127);
            let keycenter = r
                .get("pitch_keycenter")
                .and_then(|k| parse_key(k))
                .or(key)
                .unwrap_or(((lokey as u16 + hikey as u16) / 2) as u8);
            let vel = |k: &str, d: u8| r.get(k).and_then(|v| v.parse::<u8>().ok()).unwrap_or(d);
            let first_variation = r.get("seq_position").map(|v| v.trim() == "1").unwrap_or(true)
                && r.get("lorand").and_then(|v| v.parse::<f32>().ok()).map(|v| v <= 0.0).unwrap_or(true);
            Some(Region {
                sample: format!("{}{}", default_path.replace('\\', "/"), sample),
                lokey,
                hikey,
                keycenter,
                lovel: vel("lovel", 0),
                hivel: vel("hivel", 127),
                first_variation,
                on_release: r.get("trigger").map(|t| t == "release").unwrap_or(false),
            })
        })
        .collect()
}

/// The best region for velocity `vel` among `candidates`: one whose velocity range holds
/// it (else the loudest layer), preferring the first round-robin.
fn best<'a>(candidates: impl Iterator<Item = &'a Region>, vel: u8) -> Option<&'a Region> {
    candidates.filter(|r| !r.on_release).max_by_key(|r| {
        let holds = r.lovel <= vel && vel <= r.hivel;
        (holds, r.first_variation, if holds { 0 } else { r.hivel as i32 })
    })
}

/// One region per key centre for a melodic instrument (at most `max` of them, spread
/// evenly over the range), as `(key centre, region)`.
pub fn pick_notes(regions: &[Region], max: usize) -> Vec<(u8, Region)> {
    let mut centres: Vec<u8> = regions.iter().filter(|r| !r.on_release).map(|r| r.keycenter).collect();
    centres.sort_unstable();
    centres.dedup();
    if max > 0 && centres.len() > max {
        let n = centres.len();
        centres = (0..max).map(|i| centres[i * (n - 1) / (max - 1).max(1)]).collect();
        centres.dedup();
    }
    centres
        .into_iter()
        .filter_map(|c| best(regions.iter().filter(|r| r.keycenter == c), 100).map(|r| (c, r.clone())))
        .collect()
}

/// The region a drum kit plays for `key` at a strong-but-not-maximum hit.
pub fn pick_key(regions: &[Region], key: u8) -> Option<Region> {
    best(regions.iter().filter(|r| r.lokey <= key && key <= r.hikey), 100).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SFZ: &str = r#"
//+ Name: Test
<control> default_path=samples/
<global>
 ampeg_release=0.5
 hivel=69
<group>
<region>
 hikey=32 lokey=27
 pitch_keycenter=30
 sample=F#1v60.flac
<global>
 lovel=70
<group>
<region> lokey=27 hikey=32 pitch_keycenter=30 sample=F#1v100.flac
<region> key=c4 sample=Mid C v100.flac  // spaces in the name
<region> key=60 trigger=release sample=noise.flac
<group> key=48 lovel=90 hivel=127
<region> lorand=0 hirand=0.5 sample=kick a.flac
<region> lorand=0.5 hirand=1 sample=kick b.flac
"#;

    #[test]
    fn parses_regions_with_inheritance() {
        let r = parse(SFZ);
        assert_eq!(r.len(), 6);
        assert_eq!(r[0].sample, "samples/F#1v60.flac");
        assert_eq!((r[0].lokey, r[0].hikey, r[0].keycenter, r[0].hivel), (27, 32, 30, 69));
        assert_eq!((r[1].lovel, r[1].hivel), (70, 127));
        assert_eq!(r[2].sample, "samples/Mid C v100.flac");
        assert_eq!(r[2].keycenter, 60);
        assert!(r[3].on_release);
        assert!(r[4].first_variation && !r[5].first_variation);
    }

    #[test]
    fn picks_the_loud_layer_and_skips_release_regions() {
        let r = parse(SFZ);
        let notes = pick_notes(&r, 0);
        let f1 = notes.iter().find(|(c, _)| *c == 30).unwrap();
        assert_eq!(f1.1.sample, "samples/F#1v100.flac");
        let c4 = notes.iter().find(|(c, _)| *c == 60).unwrap();
        assert_eq!(c4.1.sample, "samples/Mid C v100.flac");
        assert_eq!(pick_key(&r, 48).unwrap().sample, "samples/kick a.flac");
    }

    #[test]
    fn note_names_and_spreading() {
        assert_eq!(parse_key("c4"), Some(60));
        assert_eq!(parse_key("F#3"), Some(54));
        assert_eq!(parse_key("eb2"), Some(39));
        assert_eq!(parse_key("x9"), None);
        let regions: Vec<Region> = (40..60)
            .map(|k| Region {
                sample: format!("{k}.flac"),
                lokey: k,
                hikey: k,
                keycenter: k,
                lovel: 0,
                hivel: 127,
                first_variation: true,
                on_release: false,
            })
            .collect();
        let picked = pick_notes(&regions, 5);
        let keys: Vec<u8> = picked.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys.first(), Some(&40));
        assert_eq!(keys.last(), Some(&59));
        assert_eq!(keys.len(), 5);
    }
}
