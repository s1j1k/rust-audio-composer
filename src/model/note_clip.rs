use super::note::Note;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteClip {
    pub id: u64,
    pub name: String,
    /// Timeline position where the clip starts.
    pub start_beat: f64,
    /// Full content length (one loop iteration before trim).
    pub content_length: f64,
    /// Original content length — used to recover trimmed content when extending.
    pub source_length: f64,
    /// Non-destructive trim from the start of content.
    pub trim_start: f64,
    /// Non-destructive trim from the end of content.
    pub trim_end: f64,
    pub loop_enabled: bool,
    /// How far the clip extends on the timeline when looping.
    pub loop_end_beat: f64,
    /// Notes with `start_beat` relative to clip content origin (0).
    pub notes: Vec<Note>,
    /// Set for an audio clip (an imported, recorded or Freesound sound that plays as-is,
    /// unpitched). Audio clips have no notes; content position 0 is the file's start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioSource>,
}

/// The sound file behind an audio clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioSource {
    /// Path of the (mono WAV) copy in the audio folder.
    pub file: String,
    pub duration_secs: f64,
    /// Clip gain (1 = as recorded).
    #[serde(default = "unity")]
    pub gain: f32,
    /// Where the sound came from (Freesound sounds keep their licence and author).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<crate::library::SampleCredit>,
}

fn unity() -> f32 {
    1.0
}

impl NoteClip {
    pub fn new(id: u64, name: String, start_beat: f64) -> Self {
        Self {
            id,
            name,
            start_beat,
            content_length: 4.0,
            source_length: 4.0,
            trim_start: 0.0,
            trim_end: 0.0,
            loop_enabled: false,
            loop_end_beat: start_beat + 4.0,
            notes: Vec::new(),
            audio: None,
        }
    }

    /// A clip playing `source` from its start, `beats_per_sec` long per second of audio.
    pub fn new_audio(id: u64, name: String, start_beat: f64, source: AudioSource, beats_per_sec: f64) -> Self {
        let len = (source.duration_secs * beats_per_sec).max(1.0 / 64.0);
        let mut clip = Self::new(id, name, start_beat);
        clip.content_length = len;
        clip.source_length = len;
        clip.loop_end_beat = start_beat + len;
        clip.audio = Some(source);
        clip
    }

    pub fn is_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// Audio clips: where playback at song `beat` is, if the clip is sounding there.
    /// Returns `(pass, from_secs, to_secs)`: which loop pass (0 when not looping), the
    /// position in the file, and where in the file this pass's window ends.
    pub fn audio_position(&self, beat: f64, beats_per_sec: f64) -> Option<(u64, f64, f64)> {
        self.audio.as_ref()?;
        if beat < self.start_beat - 1e-9 || beat >= self.timeline_end() - 1e-9 || beats_per_sec <= 0.0 {
            return None;
        }
        let len = self.visible_length();
        let k = if self.loop_enabled && len > 1e-3 {
            ((beat - self.start_beat) / len).floor().max(0.0)
        } else {
            0.0
        };
        let pass_start = self.start_beat + k * len;
        let pass_end = (pass_start + len).min(self.timeline_end());
        let from = self.trim_start + (beat - pass_start).max(0.0);
        let to = self.trim_start + (pass_end - pass_start);
        Some((k as u64, from / beats_per_sec, to / beats_per_sec))
    }

    pub fn from_legacy_notes(id: u64, notes: Vec<Note>) -> Self {
        let mut clip = Self::new(id, "Imported".to_string(), 0.0);
        if notes.is_empty() {
            return clip;
        }
        let min_start = notes.iter().map(|n| n.start_beat).fold(f64::MAX, f64::min);
        clip.start_beat = min_start;
        clip.notes = notes
            .into_iter()
            .map(|mut n| {
                n.start_beat -= min_start;
                n
            })
            .collect();
        clip.recompute_bounds();
        clip
    }

    pub fn visible_length(&self) -> f64 {
        (self.content_length - self.trim_start - self.trim_end).max(0.25)
    }

    pub fn visible_content_end(&self) -> f64 {
        self.content_length - self.trim_end
    }

    pub fn timeline_end(&self) -> f64 {
        if self.loop_enabled {
            self.loop_end_beat.max(self.start_beat + self.visible_length())
        } else {
            self.start_beat + self.visible_length()
        }
    }

    /// Timeline beat of content position 0. Notes are stored relative to this, and it
    /// doesn't move when the clip is trimmed: `start_beat` is where the *visible*
    /// window starts (content position `trim_start`). Trimming only moves the window, so
    /// hidden notes come back when an edge is dragged out again.
    pub fn origin(&self) -> f64 {
        self.start_beat - self.trim_start
    }

    /// Content position of a timeline beat.
    pub fn rel(&self, beat: f64) -> f64 {
        beat - self.origin()
    }

    /// A note plays if it *starts* inside the visible window; it is cut off at the
    /// window's end (see [`Self::note_play_length`]).
    pub fn note_is_visible(&self, note: &Note) -> bool {
        note.start_beat >= self.trim_start - 0.001
            && note.start_beat < self.visible_content_end() - 0.001
    }

    pub fn note_absolute_start(&self, note: &Note) -> f64 {
        self.origin() + note.start_beat
    }

    pub fn note_absolute_end(&self, note: &Note) -> f64 {
        self.origin() + note.end_beat()
    }

    /// How long a note triggered at `trigger` actually sounds: its length, cut off at the
    /// end of the visible window (or of that loop pass).
    pub fn note_play_length(&self, note: &Note, trigger: f64) -> f64 {
        let len = self.visible_length();
        let pass_end = if self.loop_enabled && len > 0.01 {
            let k = ((trigger - self.start_beat) / len).floor().max(0.0);
            self.start_beat + (k + 1.0) * len
        } else {
            self.timeline_end()
        };
        note.duration_beats.min((pass_end - trigger).max(0.0))
    }

    /// Widen the visible window so content `rel_start..rel_end` shows (after writing or
    /// moving a note outside it). The notes stay where they are on the timeline.
    pub fn reveal(&mut self, rel_start: f64, rel_end: f64) {
        let rel_start = rel_start.max(0.0);
        if rel_start < self.trim_start {
            let d = self.trim_start - rel_start;
            self.trim_start -= d;
            self.start_beat -= d;
        }
        if rel_end > self.source_length {
            self.source_length = rel_end;
            self.content_length = rel_end;
        }
        if rel_end > self.visible_content_end() {
            self.trim_end = (self.source_length - rel_end).max(0.0);
        }
        if self.loop_enabled {
            self.loop_end_beat = self.loop_end_beat.max(self.start_beat + self.visible_length());
        } else {
            self.loop_end_beat = self.start_beat + self.visible_length();
        }
    }

    /// Drag the left edge to timeline `beat` (from a drag that began with the clip's
    /// origin at `origin`): hides or recovers notes, content stays in place.
    pub fn drag_left_edge(&mut self, origin: f64, beat: f64) {
        let max_trim = (self.source_length - self.trim_end - 0.25).max(0.0);
        let trim = (beat - origin).clamp((-origin).max(0.0), max_trim).max(0.0);
        self.trim_start = trim;
        self.start_beat = origin + trim;
        self.content_length = self.source_length;
        self.fix_loop_end();
    }

    /// Drag the right edge to timeline `beat`: hides or recovers notes, and past the end
    /// of the recorded content it adds empty space.
    pub fn drag_right_edge(&mut self, beat: f64) {
        let rel_end = (beat - self.origin()).max(self.trim_start + 0.25);
        if rel_end > self.source_length {
            self.source_length = rel_end;
            self.content_length = rel_end;
            self.trim_end = 0.0;
        } else {
            self.trim_end = self.source_length - rel_end;
        }
        self.fix_loop_end();
    }

    fn fix_loop_end(&mut self) {
        if self.loop_enabled {
            self.loop_end_beat = self.loop_end_beat.max(self.start_beat + self.visible_length());
        } else {
            self.loop_end_beat = self.start_beat + self.visible_length();
        }
    }

    pub fn add_note(&mut self, note: Note) {
        self.notes.push(note);
        self.notes.sort_by(|a, b| {
            a.start_beat
                .partial_cmp(&b.start_beat)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        self.recompute_bounds();
    }

    pub fn recompute_bounds(&mut self) {
        if self.notes.is_empty() {
            return;
        }
        let content_end = self
            .notes
            .iter()
            .map(|n| n.end_beat())
            .fold(0.0_f64, f64::max)
            .max(0.25);
        let bar = 4.0_f64;
        let rounded = (content_end / bar).ceil() * bar;
        // Grow (to a whole bar) only when notes run past the end, so a clip split at a
        // beat keeps its exact length.
        if content_end > self.source_length + 1e-9 {
            self.source_length = rounded;
        }
        self.content_length = self.source_length;
        if !self.loop_enabled {
            self.loop_end_beat = self.start_beat + self.visible_length();
        } else {
            self.loop_end_beat = self.loop_end_beat.max(self.start_beat + self.visible_length());
        }
    }

    pub fn finalize_recording(&mut self) {
        self.recompute_bounds();
        if self.name == "Recording…" {
            self.name = format!("Take {}", self.id);
        }
    }

    /// Beat times this note should fire, including loop repetitions.
    pub fn note_trigger_times(&self, note: &Note, total_beats: f64) -> Vec<f64> {
        if !self.note_is_visible(note) {
            return vec![];
        }
        let abs_start = self.note_absolute_start(note);
        if !self.loop_enabled {
            if abs_start < total_beats + 0.001 {
                return vec![abs_start];
            }
            return vec![];
        }

        let loop_len = self.visible_length();
        if loop_len < 0.01 {
            return vec![];
        }

        let loop_start = self.start_beat;
        let loop_timeline_end = self.loop_end_beat;
        let note_offset = note.start_beat - self.trim_start;

        let mut times = Vec::new();
        let mut iteration = 0.0_f64;
        loop {
            let trigger = loop_start + iteration * loop_len + note_offset;
            if trigger >= loop_timeline_end - 0.001 {
                break;
            }
            if trigger < total_beats + 0.001 {
                times.push(trigger);
            }
            iteration += 1.0;
            if iteration > 10_000.0 {
                break;
            }
        }
        times
    }

    /// Stretch (factor > 1, slower) or squeeze (factor < 1, faster) the clip in time:
    /// note positions and lengths, the content and the trims all scale; the clip's left
    /// edge stays where it is on the timeline. A looping clip keeps its loop end, so it
    /// repeats more (or fewer) times in the same span.
    pub fn scale_time(&mut self, factor: f64) {
        if !(factor.is_finite() && factor > 0.0) || (factor - 1.0).abs() < 1e-9 {
            return;
        }
        for n in &mut self.notes {
            n.start_beat *= factor;
            n.duration_beats = (n.duration_beats * factor).max(1.0 / 64.0);
        }
        self.content_length *= factor;
        self.source_length *= factor;
        self.trim_start *= factor;
        self.trim_end *= factor;
        if self.loop_enabled {
            self.loop_end_beat = self.loop_end_beat.max(self.start_beat + self.visible_length());
        } else {
            self.loop_end_beat = self.start_beat + self.visible_length();
        }
    }

    pub fn offset_on_timeline(&mut self, beat_delta: f64) {
        self.start_beat = (self.start_beat + beat_delta).max(0.0);
        if self.loop_enabled {
            self.loop_end_beat = (self.loop_end_beat + beat_delta).max(self.start_beat + self.visible_length());
        }
    }

    pub fn set_trim_start(&mut self, trim: f64) {
        let max_trim = (self.source_length - self.trim_end - 0.25).max(0.0);
        self.trim_start = trim.clamp(0.0, max_trim);
        self.content_length = self.source_length;
    }

    pub fn set_trim_end(&mut self, trim: f64) {
        let max_trim = (self.source_length - self.trim_start - 0.25).max(0.0);
        self.trim_end = trim.clamp(0.0, max_trim);
        self.content_length = self.source_length;
    }

    pub fn set_loop_end(&mut self, end_beat: f64) {
        self.loop_end_beat = end_beat.max(self.start_beat + self.visible_length());
    }

    pub fn notes_in_visible_range(&self, rel_start: f64, rel_end: f64) -> Vec<usize> {
        self.notes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.start_beat >= rel_start && n.start_beat < rel_end)
            .map(|(i, _)| i)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip_with(notes: &[(u8, f64, f64)]) -> NoteClip {
        let mut c = NoteClip::new(1, "c".into(), 8.0);
        for &(p, b, d) in notes {
            c.add_note(Note::new(p, b, d));
        }
        c
    }

    fn playing(c: &NoteClip) -> Vec<(u8, f64)> {
        let mut v: Vec<(u8, f64)> = c
            .notes
            .iter()
            .flat_map(|n| c.note_trigger_times(n, 1000.0).into_iter().map(move |t| (n.pitch, t)))
            .collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        v
    }

    #[test]
    fn trimming_the_left_edge_hides_notes_in_place_and_recovers_them() {
        let mut c = clip_with(&[(60, 0.0, 1.0), (62, 1.0, 1.0), (64, 2.0, 1.0)]);
        assert_eq!(playing(&c), vec![(60, 8.0), (62, 9.0), (64, 10.0)]);
        let origin = c.origin();
        c.drag_left_edge(origin, 9.5);
        assert_eq!(c.start_beat, 9.5);
        // 62 starts before the new edge: hidden; 64 stays at beat 10.
        assert_eq!(playing(&c), vec![(64, 10.0)]);
        c.drag_left_edge(origin, 7.0); // can't go before the content start
        assert_eq!(c.start_beat, 8.0);
        assert_eq!(playing(&c), vec![(60, 8.0), (62, 9.0), (64, 10.0)]);
    }

    #[test]
    fn trimming_the_right_edge_hides_and_recovers_and_can_add_space() {
        let mut c = clip_with(&[(60, 0.0, 1.0), (64, 3.0, 1.0)]);
        c.drag_right_edge(10.0);
        assert_eq!(c.visible_length(), 2.0);
        assert_eq!(playing(&c), vec![(60, 8.0)]);
        c.drag_right_edge(14.0); // past the recorded 4 beats: empty space
        assert_eq!(c.visible_length(), 6.0);
        assert_eq!(playing(&c), vec![(60, 8.0), (64, 11.0)]);
    }

    #[test]
    fn notes_crossing_the_edge_are_cut_off() {
        let mut c = clip_with(&[(60, 0.0, 3.0)]);
        c.drag_right_edge(9.0);
        let n = c.notes[0].clone();
        assert_eq!(c.note_play_length(&n, 8.0), 1.0);
    }

    #[test]
    fn scale_time_halves_positions_and_keeps_left_edge() {
        let mut c = NoteClip::new(1, "c".into(), 8.0);
        c.add_note(Note::new(60, 0.0, 1.0));
        c.add_note(Note::new(62, 2.0, 2.0));
        c.recompute_bounds();
        let len = c.visible_length();
        c.scale_time(0.5);
        assert_eq!(c.start_beat, 8.0);
        assert!((c.visible_length() - len * 0.5).abs() < 1e-9);
        assert!((c.notes[1].start_beat - 1.0).abs() < 1e-9);
        assert!((c.notes[1].duration_beats - 1.0).abs() < 1e-9);
        assert!((c.loop_end_beat - (8.0 + len * 0.5)).abs() < 1e-9);
    }

    fn audio_clip(start: f64, secs: f64) -> NoteClip {
        let src = AudioSource { file: "x.wav".into(), duration_secs: secs, gain: 1.0, credit: None };
        NoteClip::new_audio(9, "a".into(), start, src, 2.0) // 120 bpm
    }

    #[test]
    fn audio_clip_length_and_position() {
        let c = audio_clip(4.0, 2.0);
        assert!((c.visible_length() - 4.0).abs() < 1e-9);
        assert_eq!(c.audio_position(3.9, 2.0), None);
        let (pass, from, to) = c.audio_position(5.0, 2.0).unwrap();
        assert_eq!(pass, 0);
        assert!((from - 0.5).abs() < 1e-9 && (to - 2.0).abs() < 1e-9);
        assert_eq!(c.audio_position(8.0, 2.0), None);
    }

    #[test]
    fn trimmed_looping_audio_clip_positions() {
        let mut c = audio_clip(0.0, 2.0);
        c.drag_left_edge(0.0, 1.0); // skip the first half second
        c.drag_right_edge(3.0); // window is file 0.5 s .. 1.5 s, at beats 1..3
        c.loop_enabled = true;
        c.set_loop_end(6.0); // passes at 1, 3 and a half pass at 5
        let (pass, from, to) = c.audio_position(4.5, 2.0).unwrap();
        assert_eq!(pass, 1);
        assert!((from - 1.25).abs() < 1e-9, "{from}");
        assert!((to - 1.5).abs() < 1e-9);
        // The last pass is cut off at the loop end.
        let (pass, from, to) = c.audio_position(5.5, 2.0).unwrap();
        assert_eq!(pass, 2);
        assert!((from - 0.75).abs() < 1e-9, "{from}");
        assert!((to - 1.0).abs() < 1e-9, "{to}");
    }

    #[test]
    fn note_clips_have_no_audio_position_and_load_without_audio_field() {
        let c = NoteClip::new(1, "n".into(), 0.0);
        assert_eq!(c.audio_position(1.0, 2.0), None);
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("audio"));
        let back: NoteClip = serde_json::from_str(&json).unwrap();
        assert!(!back.is_audio());
    }
}
