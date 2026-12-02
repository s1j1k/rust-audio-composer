//! Downloadable sound packs: extra sampled instruments and drum kits, grouped by style.
//!
//! The built-in instruments (synthesized presets and kits) are always there and need no
//! download. Packs add real recordings on top: each one is a list of SFZ instruments
//! from the FreePats project (CC0, plus one CC BY drum kit), installed into the user's
//! Instrument Library the same way as a Freesound import. Only the samples that are
//! actually used are downloaded (one per key centre, at a strong velocity), so a whole
//! pack is a few to a few tens of MB. Install one pack, or all of them at once.
//!
//! Every pack instrument keeps its source, author and licence as a credit.

use super::{sfz, SampleCredit};
use crate::model::DrumKind;

/// Where a kit's drum comes from.
#[derive(Clone, Copy, Debug)]
pub enum KitSource {
    /// The SFZ region(s) on this key.
    Key(u8),
    /// A file in the repository (for collections without a usable SFZ mapping).
    File(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub enum ItemKind {
    /// Played across the keyboard; keep at most this many sampled notes.
    Melodic { max_zones: usize },
    Kit(&'static [(DrumKind, KitSource)]),
}

#[derive(Clone, Copy, Debug)]
pub struct PackItem {
    /// Name it gets in the instrument pickers.
    pub name: &'static str,
    /// FreePats repository (github.com/freepats/<repo>).
    pub repo: &'static str,
    /// SFZ file inside the repository (unused for `KitSource::File` kits).
    pub sfz: &'static str,
    pub kind: ItemKind,
    pub license: &'static str,
    pub author: &'static str,
    pub blurb: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Pack {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// Download size of the whole pack (measured by `all_pack_items_resolve`).
    pub size_mb: u32,
    pub items: &'static [PackItem],
}

const CC0: &str = "Creative Commons 0";
const FREEPATS: &str = "FreePats project (freepats.zenvoid.org)";

const fn melodic(name: &'static str, repo: &'static str, sfz: &'static str, max_zones: usize, blurb: &'static str) -> PackItem {
    PackItem { name, repo, sfz, kind: ItemKind::Melodic { max_zones }, license: CC0, author: FREEPATS, blurb }
}

use DrumKind::*;
use KitSource::{File, Key};

pub const PACKS: &[Pack] = &[
    Pack {
        id: "electronic",
        size_mb: 38,
        name: "Electronic Synths",
        description: "Sampled analog-style basses, leads, pads and an extra analog drum kit. House, techno, synthwave, EDM.",
        items: &[
            melodic("Synth Bass 1", "synth-bass-1", "SynthBass1 20190723.sfz", 16, "Round analog bass"),
            melodic("Synth Bass 2", "synth-bass-2", "SynthBass2 20210405.sfz", 16, "Punchy synth bass"),
            melodic("Synth Bass & Lead", "synth-bass-lead", "SynthBassLead 20200522.sfz", 18, "Bass that doubles as a lead"),
            melodic("Square Lead", "synth-square", "SynthSquare 20200512.sfz", 19, "Hollow square-wave lead"),
            melodic("Crystal", "synth-crystal", "SynthCrystal 20190812.sfz", 12, "Glassy bell synth"),
            melodic("Sweep Pad", "sweep-pad", "SweepPad 20190813.sfz", 13, "Filter-sweep pad"),
            melodic("Fifths Lead", "synth-fifths", "SynthFifths 20200519.sfz", 15, "Rave-style fifths"),
            melodic("Sci-Fi", "synth-scifi", "SynthSciFi 20200517.sfz", 12, "Spacey effect synth"),
            PackItem {
                name: "Analog Kit 2",
                repo: "synthesizer-percussion",
                sfz: "",
                kind: ItemKind::Kit(&[
                    (Kick, File("samples/Kick06.flac")),
                    (Snare, File("samples/Snare14.flac")),
                    (Clap, File("samples/Clap01.flac")),
                    (ClosedHat, File("samples/ClosedHiHat02-01.flac")),
                    (OpenHat, File("samples/OpenHiHat02-01.flac")),
                    (LowTom, File("samples/LowTom02-02.flac")),
                    (MidTom, File("samples/MidTom02-02.flac")),
                    (HighTom, File("samples/HighTom02-02.flac")),
                    (Cymbal, File("samples/Cymbal02.flac")),
                    (Shaker, File("samples/ShakerLong01.flac")),
                ]),
                license: CC0,
                author: FREEPATS,
                blurb: "Vintage drum-machine sounds",
            },
        ],
    },
    Pack {
        id: "hiphop",
        size_mb: 40,
        name: "Hip Hop & Soul",
        description: "Electric pianos, real bass guitar, jazz guitar, an old upright piano, brass and a recorded acoustic drum kit for boom bap and soul.",
        items: &[
            melodic("FM Piano 1", "fm-piano1", "FM-Piano1 20190916.sfz", 12, "DX-style electric piano"),
            melodic("FM Piano 2", "fm-piano2", "FM-Piano2 20161112.sfz", 12, "Brighter FM electric piano"),
            melodic("Finger Bass", "electric-bass-YR", "FingerBassYR 20190930.sfz", 12, "Real electric bass, fingered"),
            melodic("Lately Bass", "lately-bass", "LatelyBass 20240409.sfz", 11, "Classic FM synth bass"),
            melodic("Old Upright Piano", "old-piano-FB", "PianoFB small 20200401.sfz", 23, "Characterful old piano"),
            melodic("Synth Brass", "synth-brass-1", "SynthBrass1 20210426.sfz", 12, "80s synth brass"),
            melodic("Jazz Guitar", "electric-guitar-FSBS-jazz", "EGuitarFSBS-jazz bridge small 20260807.sfz", 13, "Clean jazz electric guitar"),
            PackItem {
                name: "Acoustic Kit (Muldjord)",
                repo: "muldjordkit",
                sfz: "MuldjordKit 20201018.sfz",
                kind: ItemKind::Kit(&[
                    (Kick, Key(48)),
                    (Snare, Key(50)),
                    (Clap, Key(65)), // snare rim / rest stroke
                    (ClosedHat, Key(52)),
                    (OpenHat, Key(53)),
                    (LowTom, Key(64)),
                    (MidTom, Key(62)),
                    (HighTom, Key(61)),
                    (Cymbal, Key(58)),
                    (Shaker, Key(55)), // ride bell
                ]),
                license: "Attribution",
                author: "Lars Muldjord — drum samples provided by DrumGizmo.org (FreePats version by roberto@zenvoid.org)",
                blurb: "Real acoustic drum kit (CC BY 4.0: credit \"Drum samples provided by DrumGizmo.org\")",
            },
        ],
    },
    Pack {
        id: "atmos",
        size_mb: 48,
        name: "DnB & Atmospheres",
        description: "Choirs, strings, bowed and cinematic pads, bells and a hang drum for liquid DnB, ambient and film-style intros.",
        items: &[
            melodic("Choir Pad", "synth-pad-choir", "SynthPadChoir 20200516.sfz", 12, "Synth choir"),
            melodic("Synth Strings", "synth-strings-1", "SynthStrings1 20200528.sfz", 12, "Lush string machine"),
            melodic("Synth Strings 2", "synth-strings-2", "SynthStrings2 20200528.sfz", 12, "Brighter string machine"),
            melodic("Bowed Pad", "synth-pad-bowed", "SynthPadBowed 20190719.sfz", 16, "Slow, bowed glass pad"),
            melodic("Soundtrack Pad", "synth-soundtrack", "SynthSoundtrack 20200521.sfz", 15, "Cinematic evolving pad"),
            melodic("New Age Pad", "new-age", "NewAge 20190730.sfz", 16, "Bell-pad"),
            melodic("Goblins", "synth-goblins", "SynthGoblins 20200612.sfz", 12, "Eerie FX pad"),
            melodic("Hang Drum", "hang-D-minor", "Hang-D-minor 20220330.sfz", 9, "Hang tuned in D minor"),
            melodic("Tubular Bells", "tubular-bells1", "TubularBells small 20241130.sfz", 10, "Orchestral chimes"),
        ],
    },
    Pack {
        id: "world",
        size_mb: 19,
        name: "World & Acoustic",
        description: "Hand percussion kit, nylon guitar, ukulele, ocarina, accordion, timpani and tuned glasses.",
        items: &[
            PackItem {
                name: "World Percussion Kit",
                repo: "world-percussion",
                sfz: "WorldPercussion 20200905.sfz",
                kind: ItemKind::Kit(&[
                    (Kick, Key(48)),      // cajón (bass)
                    (Snare, Key(50)),     // cajón (slap)
                    (Clap, Key(59)),      // hand clap
                    (ClosedHat, Key(55)), // egg shaker fast
                    (OpenHat, Key(57)),   // tambourine
                    (LowTom, Key(63)),    // low conga
                    (MidTom, Key(62)),    // conga
                    (HighTom, Key(52)),   // bongo high
                    (Cymbal, Key(58)),    // tambourine fast
                    (Shaker, Key(67)),    // maracas
                ]),
                license: CC0,
                author: FREEPATS,
                blurb: "Cajón, congas, bongos, shakers",
            },
            melodic("Nylon Guitar", "spanish-classical-guitar", "SpanishClassicalGuitar-20190618.sfz", 16, "Spanish classical guitar"),
            melodic("Ukulele", "ukulele1", "Ukulele 20260811.sfz", 15, "Ukulele"),
            melodic("Ocarina", "ocarina1", "Ocarina 20241002.sfz", 12, "Ocarina"),
            melodic("Button Accordion", "button-accordion-HN", "PRESET Button Accordion HN tuned.sfz", 17, "Button accordion"),
            melodic("Timpani", "timpani", "Timpani 20240809.sfz", 11, "Orchestral timpani"),
            melodic("Glass Harp", "glass", "Glass-20191227.sfz", 20, "Tuned glasses of water"),
        ],
    },
];

pub fn get(id: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.id == id)
}

pub fn is_installed(item: &PackItem) -> bool {
    super::exists(item.name)
}

/// Installed items / all items of a pack.
pub fn progress(pack: &Pack) -> (usize, usize) {
    (pack.items.iter().filter(|i| is_installed(i)).count(), pack.items.len())
}

fn raw_url(repo: &str, path: &str) -> String {
    let encoded: String = path
        .split('/')
        .map(super::freesound::encode)
        .collect::<Vec<_>>()
        .join("/");
    format!("https://raw.githubusercontent.com/freepats/{repo}/HEAD/{encoded}")
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let resp = ureq::get(url)
        .set("User-Agent", "ChorDAW/0.1")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("download failed ({code}): {url}"),
            e => format!("couldn't download ({e})"),
        })?;
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut resp.into_reader(), &mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

fn decode(bytes: Vec<u8>, path: &str) -> Result<(Vec<f32>, f32), String> {
    let ext = path.rsplit('.').next().map(|e| e.to_ascii_lowercase());
    super::decode_to_mono(bytes, ext.as_deref())
}

fn credit(item: &PackItem, what: &str) -> SampleCredit {
    SampleCredit {
        title: format!("{} — {what}", item.name),
        author: item.author.to_string(),
        license: item.license.to_string(),
        url: format!("https://github.com/freepats/{}", item.repo),
        source: "FreePats".to_string(),
    }
}

/// Download and install one pack item into the Instrument Library. `progress` is told
/// what's happening. An item that's already installed is replaced.
pub fn install_item(pack: &Pack, item: &PackItem, progress: &dyn Fn(String)) -> Result<(), String> {
    if super::exists(item.name) {
        super::delete(item.name)?;
    }
    let result = match item.kind {
        ItemKind::Melodic { max_zones } => install_melodic(item, max_zones, progress),
        ItemKind::Kit(map) => install_kit(item, map, progress),
    };
    match result {
        Ok(()) => super::set_pack(item.name, pack.name),
        Err(e) => {
            // Don't leave half an instrument behind.
            let _ = super::delete(item.name);
            Err(format!("{}: {e}", item.name))
        }
    }
}

fn install_melodic(item: &PackItem, max_zones: usize, progress: &dyn Fn(String)) -> Result<(), String> {
    let text = String::from_utf8_lossy(&fetch(&raw_url(item.repo, item.sfz))?).to_string();
    let notes = sfz::pick_notes(&sfz::parse(&text), max_zones);
    if notes.is_empty() {
        return Err("no samples found in the instrument file".to_string());
    }
    let n = notes.len();
    for (i, (midi, region)) in notes.iter().enumerate() {
        progress(format!("{} — note {}/{n}", item.name, i + 1));
        let (data, rate) = decode(fetch(&raw_url(item.repo, &region.sample))?, &region.sample)?;
        super::add_sample(item.name, *midi, data, rate, credit(item, &crate::music::pitch_to_name(*midi)))?;
    }
    Ok(())
}

fn install_kit(item: &PackItem, map: &[(DrumKind, KitSource)], progress: &dyn Fn(String)) -> Result<(), String> {
    let regions = if item.sfz.is_empty() {
        Vec::new()
    } else {
        sfz::parse(&String::from_utf8_lossy(&fetch(&raw_url(item.repo, item.sfz))?))
    };
    for (i, (kind, src)) in map.iter().enumerate() {
        progress(format!("{} — {} ({}/{})", item.name, kind.label(), i + 1, map.len()));
        let path = match src {
            KitSource::File(p) => p.to_string(),
            KitSource::Key(k) => sfz::pick_key(&regions, *k)
                .ok_or_else(|| format!("no sample on key {k}"))?
                .sample,
        };
        let (data, rate) = decode(fetch(&raw_url(item.repo, &path))?, &path)?;
        super::add_kit_piece(item.name, *kind, data, rate, credit(item, kind.label()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_are_well_formed() {
        let mut names = std::collections::HashSet::new();
        for p in PACKS {
            assert!(!p.items.is_empty());
            for i in p.items {
                assert!(names.insert(i.name), "duplicate item name {}", i.name);
                let c = credit(i, "x");
                assert!(c.allowed_in_songs(), "{} licence", i.name);
                match i.kind {
                    ItemKind::Melodic { max_zones } => assert!(max_zones > 0 && i.sfz.ends_with(".sfz")),
                    ItemKind::Kit(map) => {
                        // Every drum of the sequencer has a sound.
                        for k in DrumKind::all() {
                            assert!(map.iter().any(|(d, _)| d == k), "{} lacks {:?}", i.name, k);
                        }
                        let needs_sfz = map.iter().any(|(_, s)| matches!(s, KitSource::Key(_)));
                        assert_eq!(needs_sfz, !i.sfz.is_empty(), "{}", i.name);
                    }
                }
                // No clash with built-in instrument names.
                assert_eq!(crate::model::InstrumentId::from_label(i.name), crate::model::InstrumentId::Custom(i.name.to_string()));
            }
        }
    }

    #[test]
    fn urls_are_encoded() {
        assert_eq!(
            raw_url("muldjordkit", "MuldjordKit 20201018.sfz"),
            "https://raw.githubusercontent.com/freepats/muldjordkit/HEAD/MuldjordKit%2020201018.sfz"
        );
        assert!(raw_url("x", "samples/F#1.flac").ends_with("samples/F%231.flac"));
    }

    /// Downloads a real (small) instrument and kit: `cargo test packs_install -- --ignored`.
    #[test]
    #[ignore]
    fn packs_install_from_the_network() {
        let pack = get("electronic").unwrap();
        for item in pack.items.iter().filter(|i| i.name == "Synth Bass 2" || i.name == "Analog Kit 2") {
            install_item(pack, item, &|m| println!("{m}")).unwrap();
            let inst = super::super::get(item.name).unwrap();
            assert_eq!(inst.pack.as_deref(), Some(pack.name));
            assert!(!inst.zones.is_empty() || inst.kit.len() == DrumKind::all().len());
            super::super::delete(item.name).unwrap();
        }
    }

    /// Every pack item's samples exist upstream (HEAD requests only):
    /// `cargo test all_pack_items_resolve -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn all_pack_items_resolve() {
        let mut problems = Vec::new();
        let mut total = 0u64;
        for pack in PACKS {
            for item in pack.items {
                let regions = if item.sfz.is_empty() {
                    Vec::new()
                } else {
                    sfz::parse(&String::from_utf8_lossy(&fetch(&raw_url(item.repo, item.sfz)).unwrap()))
                };
                let paths: Vec<String> = match item.kind {
                    ItemKind::Melodic { max_zones } => sfz::pick_notes(&regions, max_zones).into_iter().map(|(_, r)| r.sample).collect(),
                    ItemKind::Kit(map) => map
                        .iter()
                        .filter_map(|(k, s)| match s {
                            KitSource::File(p) => Some(p.to_string()),
                            KitSource::Key(key) => match sfz::pick_key(&regions, *key) {
                                Some(r) => Some(r.sample),
                                None => {
                                    problems.push(format!("{}: no region for {:?} (key {key})", item.name, k));
                                    None
                                }
                            },
                        })
                        .collect(),
                };
                let mut bytes = 0u64;
                for path in &paths {
                    let url = raw_url(item.repo, path);
                    match ureq::head(&url).call() {
                        Ok(r) => bytes += r.header("Content-Length").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0),
                        Err(_) => problems.push(format!("{}: missing {url}", item.name)),
                    }
                }
                total += bytes;
                println!("{:28} {:2} samples {:6.1} MB", item.name, paths.len(), bytes as f64 / 1e6);
            }
        }
        println!("total download {:.0} MB", total as f64 / 1e6);
        assert!(problems.is_empty(), "{}", problems.join("
"));
    }
}
