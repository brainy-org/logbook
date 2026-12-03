//! The final transcript as Markdown: who spoke, when, and what.
//!
//! The microphone without diarization is the person recording (`--me`);
//! the call's voices are "Speaker 1", "Speaker 2"... in order of first
//! appearance; a diarized microphone (a room) gives "Room 1", "Room 2"...
//! A voice known by name (voices.rs) takes the name instead, or keeps its
//! number with the name as a question ("Speaker 2 (Luca?)") when it is
//! not sure. A speaker's label is chosen at its first segment and kept. A speaker's consecutive segments go under one
//! heading line. The call's words no diarized turn covers (a short "Okay"
//! or "Mm-hmm" over someone else) are "Unknown speaker": they have no
//! voice, so they are given a speaker by hand, phrase by phrase (`assign`),
//! never all together, since they are often several people.
//!
//! Times are printed on the meeting's displayed clock: 00:00 is its first
//! word, not its first sample (a meeting of a series starts at the cut,
//! up to 15 minutes before anyone speaks). The `Writer` carries that one
//! offset, fixed when the final transcript is made and kept with it; segments stay
//! on the meeting's clock everywhere else
//! (docs/decisions/2026-10-29-the-meeting-starts-at-its-first-word.md).

use logbook_engine::protocol::{SpeakerVoice, Utterance};
use serde::{Deserialize, Serialize};

use crate::voices::{Library, Named};

/// The label of the call's words no speaker covers, until given one.
pub const UNKNOWN: &str = "Unknown speaker";

pub struct Meeting<'a> {
    pub utterances: &'a [Utterance],
    pub warnings: &'a [String],
    /// The person behind the microphone.
    pub me: &'a str,
    /// "2026-10-24 17:40": the displayed start, at `offset`.
    pub started: &'a str,
    /// From the first word (`offset`) to the last.
    pub duration_s: f64,
    /// Where the displayed clock starts, in seconds of the meeting.
    pub offset: f64,
    /// The speakers' voices, and the voices known by name.
    pub voices: &'a [SpeakerVoice],
    pub known: &'a Library,
}

/// The transcript, and the writer that named its speakers.
pub fn markdown(m: &Meeting) -> (String, Writer) {
    let mut writer = Writer::new(m.me, m.offset);
    let body = writer.body(m.utterances, m.voices, m.known);
    let mut out = writer.header(m.started, m.duration_s, m.warnings);
    out.push_str("---\n\n");
    out.push_str(&body);
    (out.trim_end().to_string() + "\n", writer)
}

/// What names the transcript's speakers and prints its times: kept with
/// a pending meeting and with the history, for renames.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Writer {
    me: String,
    /// (channel, speaker) → name, in order of first appearance.
    names: Vec<((String, Option<u32>), String)>,
    /// The names taken from voices, each given to one speaker only.
    #[serde(default)]
    known: Vec<String>,
    previous: Option<String>,
    /// The seconds of the meeting printed as 00:00 (`first_word`): fixed
    /// when the writer is made, with the final transcript, never changed
    /// after. 0 in a writer saved before it was kept.
    #[serde(default)]
    offset: f64,
    /// Phrases no speaker covers, given one by hand (`assign`): (channel,
    /// start, label). The phrase's own label, not its channel's.
    #[serde(default)]
    said: Vec<(String, f64, String)>,
}

/// The displayed clock's start for a meeting whose first final segments
/// are `utterances`: the earliest start, down to a whole second; 0 with
/// none (a meeting of notes only starts at its first sample).
pub fn first_word(utterances: &[Utterance]) -> f64 {
    utterances
        .iter()
        .map(|u| u.start)
        .reduce(f64::min)
        .map_or(0.0, |t| t.max(0.0).floor())
}

impl Writer {
    pub fn new(me: &str, offset: f64) -> Self {
        Self {
            me: me.to_string(),
            offset,
            ..Default::default()
        }
    }

    /// The seconds of the meeting printed as 00:00.
    pub fn offset(&self) -> f64 {
        self.offset
    }

    /// A time of the meeting on the displayed clock.
    pub fn shown(&self, t: f64) -> f64 {
        (t - self.offset).max(0.0)
    }

    /// The Markdown of the next segments; `voices`, the speakers' voices
    /// so far, are named from `known`.
    pub fn body(
        &mut self,
        utterances: &[Utterance],
        voices: &[SpeakerVoice],
        known: &Library,
    ) -> String {
        let mut body = String::new();
        for u in utterances {
            let name = self.name_of(u, voices, known);
            if self.previous.as_ref() != Some(&name) {
                body.push_str(&format!(
                    "**{}** · {}\n\n",
                    escape(&name),
                    clock(self.shown(u.start))
                ));
                self.previous = Some(name);
            }
            body.push_str(&escape(&u.text));
            body.push_str("\n\n");
        }
        body
    }

    /// "Recorded … · 1 h 2 min · Marco, Speaker 1", and the warnings.
    pub fn header(&self, started: &str, duration_s: f64, warnings: &[String]) -> String {
        // Two speakers made one (`rename`) are listed once.
        let mut speakers: Vec<&str> = Vec::new();
        for (_, n) in &self.names {
            if !speakers.contains(&n.as_str()) {
                speakers.push(n);
            }
        }
        let mut out = format!(
            "Recorded {} · {} · {}\n\n",
            started,
            duration(duration_s),
            if speakers.is_empty() {
                "no speech".to_string()
            } else {
                speakers.join(", ")
            }
        );
        for warning in warnings {
            out.push_str(&format!("> {}\n\n", escape(warning)));
        }
        out
    }

    /// The diarized speakers and their labels: (channel, speaker, label).
    pub fn labels(&self) -> Vec<(String, u32, String)> {
        self.names
            .iter()
            .filter_map(|((c, s), n)| s.map(|s| (c.clone(), s, n.clone())))
            .collect()
    }

    /// Every speaker and its label, the microphone's included, in order
    /// of first appearance: (channel, speaker, label).
    /// A name given only to phrases by hand comes last, with no speaker.
    pub fn speakers(&self) -> Vec<(String, Option<u32>, String)> {
        let mut out: Vec<(String, Option<u32>, String)> = self
            .names
            .iter()
            .map(|((c, s), n)| (c.clone(), *s, n.clone()))
            .collect();
        for (c, _, n) in &self.said {
            if !out.iter().any(|s| s.2 == *n) {
                out.push((c.clone(), None, n.clone()));
            }
        }
        out
    }

    /// The labels of the speakers a voice could name but none did: "Speaker
    /// 2", "Room 1", "Speaker 3 (Luca?)" (a name not sure), each once. Not
    /// the person recording, nor "Unknown speaker", which no voice stands for.
    pub fn unnamed(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for ((_, s), n) in &self.names {
            if s.is_some() && !self.known.contains(n) && !out.contains(n) {
                out.push(n.clone());
            }
        }
        out
    }

    /// The label of phrase `u`: given by hand, or its speaker's.
    pub fn label_of(&self, u: &Utterance) -> Option<&str> {
        self.assigned(u)
            .or_else(|| self.label(&u.channel, u.speaker))
    }

    /// The label given to phrase `u` by hand (`assign`), if any.
    pub fn assigned(&self, u: &Utterance) -> Option<&str> {
        self.said
            .iter()
            .find(|(c, s, _)| *c == u.channel && *s == u.start)
            .map(|(_, _, n)| n.as_str())
    }

    /// Whether phrase `u` is given its speaker by hand: one of the call's
    /// (or a room's) that no speaker covers, given one or still "Unknown
    /// speaker". Not the person recording, whose microphone is not diarized.
    pub fn by_hand(&self, u: &Utterance) -> bool {
        u.speaker.is_none() && u.channel != "mic"
    }

    /// Gives phrase `u`, which no speaker covers (`by_hand`), the label
    /// `to`: another speaker's (spelled as theirs, in any case), a
    /// person's name, or "Unknown speaker" again. False for a phrase whose
    /// speaker diarization found: that is a rename of the speaker.
    pub fn assign(&mut self, u: &Utterance, to: &str) -> bool {
        if !self.by_hand(u) {
            return false;
        }
        self.said
            .retain(|(c, s, _)| !(*c == u.channel && *s == u.start));
        let to = self
            .names
            .iter()
            .map(|(_, n)| n)
            .chain(self.said.iter().map(|(_, _, n)| n))
            .find(|n| n.eq_ignore_ascii_case(to))
            .cloned()
            .unwrap_or_else(|| to.to_string());
        if to.eq_ignore_ascii_case(UNKNOWN) || self.label(&u.channel, None) == Some(to.as_str()) {
            return true;
        }
        let speaker = self.names.iter().any(|(_, n)| *n == to);
        if !speaker && !self.said.iter().any(|(_, _, n)| *n == to) && !self.person(&to) {
            self.known.push(to.clone());
        }
        self.said.push((u.channel.clone(), u.start, to));
        true
    }

    /// The label of a channel's speaker, once it has spoken.
    pub fn label(&self, channel: &str, speaker: Option<u32>) -> Option<&str> {
        self.names
            .iter()
            .find(|((c, s), _)| c == channel && *s == speaker)
            .map(|(_, n)| n.as_str())
    }

    /// Whether `label` names a person: the one recording, or a name given
    /// by voice or by hand; not "Speaker 2", "Room 1", "Unknown speaker".
    pub fn person(&self, label: &str) -> bool {
        label == self.me || self.known.iter().any(|k| k == label)
    }

    /// Gives the speaker labelled `from` the label `to`: the person's name,
    /// which no other speaker of the meeting takes from then on. A `to`
    /// another speaker already has makes the two one speaker (one person
    /// split in two by diarization); one that is not a person's name
    /// ("Speaker 1") stays a speaker to name.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let unnamed = self.names.iter().any(|(_, n)| n == to) && !self.person(to);
        let mut found = false;
        let names = self.names.iter_mut().map(|(_, n)| n);
        for name in names.chain(self.said.iter_mut().map(|(_, _, n)| n)) {
            if name == from {
                *name = to.to_string();
                found = true;
            }
        }
        if found && !unnamed && !self.known.iter().any(|k| k == to) {
            self.known.push(to.to_string());
        }
        if self.previous.as_deref() == Some(from) {
            self.previous = Some(to.to_string());
        }
        found
    }

    /// The whole transcript's body with the labels already given, as the
    /// page has it: what the report is written from.
    pub fn text(
        &self,
        utterances: &[Utterance],
        voices: &[SpeakerVoice],
        known: &Library,
    ) -> String {
        let mut writer = self.clone();
        writer.previous = None;
        writer.body(utterances, voices, known)
    }

    fn name_of(&mut self, u: &Utterance, voices: &[SpeakerVoice], known: &Library) -> String {
        if let Some(name) = self.assigned(u) {
            return name.to_string();
        }
        let key = (u.channel.clone(), u.speaker);
        if let Some((_, name)) = self.names.iter().find(|(k, _)| *k == key) {
            return name.clone();
        }
        let named = u.speaker.and_then(|s| {
            let voice = voices
                .iter()
                .find(|v| v.channel == u.channel && v.speaker == s)?;
            known.name(voice, &self.known)
        });
        // Numbers go to the speakers without a name: Luca does not take
        // "Speaker 1".
        let count = |mic: bool| {
            self.names
                .iter()
                .filter(|((c, s), n)| (c == "mic") == mic && s.is_some() && !self.known.contains(n))
                .count()
        };
        let numbered = match (u.channel.as_str(), u.speaker) {
            ("mic", None) => self.me.clone(),
            ("mic", Some(_)) => format!("Room {}", count(true) + 1),
            (_, None) => UNKNOWN.to_string(),
            (_, Some(_)) => format!("Speaker {}", count(false) + 1),
        };
        let name = match named {
            Some(Named::Sure(name)) => {
                self.known.push(name.clone());
                name
            }
            Some(Named::Maybe(name)) => format!("{numbered} ({name}?)"),
            None => numbered,
        };
        self.names.push((key, name.clone()));
        name
    }
}

/// Spoken text is text: characters Markdown reads as marks are escaped.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '>' | '#' | '|' | '~'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn clock(t: f64) -> String {
    let s = t as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn duration(t: f64) -> String {
    let minutes = (t / 60.0).round() as u64;
    match minutes {
        0 => format!("{} s", t.round() as u64),
        m if m < 60 => format!("{m} min"),
        m => format!("{} h {} min", m / 60, m % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(channel: &str, speaker: Option<u32>, start: f64, text: &str) -> Utterance {
        Utterance {
            channel: channel.into(),
            speaker,
            start,
            end: start + 1.0,
            text: text.into(),
            words: Vec::new(),
        }
    }

    #[test]
    fn speakers_are_named_and_grouped() {
        let utterances = vec![
            u("mic", None, 1.0, "Buongiorno a tutti."),
            u("system", Some(3), 4.0, "Ciao Marco."),
            u("system", Some(3), 6.0, "Partiamo dal bilancio."),
            u("system", Some(0), 9.0, "Le vendite *crescono*."),
            u("mic", None, 75.0, "Perfetto."),
        ];
        let (md, _) = markdown(&Meeting {
            utterances: &utterances,
            warnings: &[],
            me: "Marco",
            started: "2026-10-24 17:40",
            duration_s: 80.0,
            offset: 0.0,
            voices: &[],
            known: &Library::default(),
        });
        assert!(
            md.starts_with("Recorded 2026-10-24 17:40 · 1 min · Marco, Speaker 1, Speaker 2\n")
        );
        assert!(md.contains(
            "**Speaker 1** · 00:04\n\nCiao Marco.\n\nPartiamo dal bilancio.\n\n**Speaker 2**"
        ));
        assert!(md.contains("Le vendite \\*crescono\\*."));
        assert!(md.contains("**Marco** · 01:15"));

        // In parts, the same text: names and the last speaker carry over.
        let mut w = Writer::new("Marco", 0.0);
        let none = Library::default();
        let parts = w.body(&utterances[..2], &[], &none) + &w.body(&utterances[2..], &[], &none);
        assert!(md.trim_end().ends_with(parts.trim_end()));
    }

    #[test]
    fn the_speakers_without_a_name_are_those_a_voice_could_name() {
        let utterances = vec![
            u("mic", None, 1.0, "Buongiorno."),
            u("system", None, 2.0, "Si sente?"),
            u("system", Some(0), 3.0, "Ciao."),
            u("system", Some(1), 4.0, "Eccomi."),
        ];
        let mut w = Writer::new("Marco", 0.0);
        w.body(&utterances, &[], &Library::default());
        // Not the person recording, nor the voice no speaker stands for.
        assert_eq!(w.unnamed(), ["Speaker 1", "Speaker 2"]);
        w.rename("Speaker 1", "Luca");
        assert_eq!(w.unnamed(), ["Speaker 2"]);
    }

    #[test]
    fn two_speakers_renamed_alike_are_one() {
        let utterances = vec![
            u("mic", None, 1.0, "Buongiorno."),
            u("system", Some(0), 2.0, "Ciao."),
            u("system", Some(1), 3.0, "Eccomi."),
            u("system", Some(2), 4.0, "Ci sono."),
        ];
        let mut w = Writer::new("Marco", 0.0);
        w.body(&utterances, &[], &Library::default());
        // Diarization split Marco: Speaker 1 is him too.
        assert!(w.rename("Speaker 1", "Marco"));
        // Speaker 3 and Speaker 2 are one person, still to be named.
        assert!(w.rename("Speaker 3", "Speaker 2"));
        assert_eq!(w.unnamed(), ["Speaker 2"]);
        assert!(
            w.header("2026-12-03 10:06", 60.0, &[])
                .ends_with("· Marco, Speaker 2\n\n")
        );
        let mut again = w.clone();
        again.previous = None;
        let text = again.body(&utterances, &[], &Library::default());
        assert_eq!(text.matches("**Marco**").count(), 1);
        assert_eq!(text.matches("**Speaker 2**").count(), 1);
    }

    #[test]
    fn phrases_no_speaker_covers_are_given_one_by_hand() {
        let utterances = vec![
            u("mic", None, 1.0, "Buongiorno."),
            u("system", Some(0), 2.0, "Ciao."),
            u("system", None, 3.0, "Okay."),
            u("system", Some(1), 4.0, "Eccomi."),
            u("system", None, 5.0, "Mm-hmm."),
        ];
        let mut w = Writer::new("Marco", 0.0);
        w.body(&utterances, &[], &Library::default());
        assert_eq!(w.label_of(&utterances[2]), Some(UNKNOWN));
        // A speaker's phrase, or the person recording's, is not given by hand.
        assert!(!w.assign(&utterances[1], "Luca"));
        assert!(!w.assign(&utterances[0], "Luca"));
        // One to another speaker, spelled as theirs; one to a new name.
        assert!(w.assign(&utterances[2], "speaker 2"));
        assert!(w.assign(&utterances[4], "Anna"));
        assert_eq!(w.label_of(&utterances[2]), Some("Speaker 2"));
        assert_eq!(w.label_of(&utterances[4]), Some("Anna"));
        assert!(w.person("Anna"));
        assert!(w.speakers().iter().any(|s| s.2 == "Anna" && s.1.is_none()));
        // Its speaker renamed, the phrase follows.
        assert!(w.rename("Speaker 2", "Luca"));
        assert_eq!(w.label_of(&utterances[2]), Some("Luca"));
        let mut again = w.clone();
        again.previous = None;
        let text = again.body(&utterances, &[], &Library::default());
        assert!(!text.contains(UNKNOWN));
        assert_eq!(text.matches("**Luca**").count(), 1);
        // And back to no one.
        assert!(w.assign(&utterances[4], "unknown speaker"));
        assert_eq!(w.label_of(&utterances[4]), Some(UNKNOWN));
    }

    #[test]
    fn times_read_from_the_first_word() {
        // A meeting cut at 11:00 in which the first word is at 07:12.3.
        let utterances = vec![
            u("system", Some(0), 432.3, "Ciao."),
            u("mic", None, 440.0, "Buongiorno."),
            u("mic", None, 4000.0, "A dopo."),
        ];
        let offset = first_word(&utterances);
        assert_eq!(offset, 432.0);
        let (md, writer) = markdown(&Meeting {
            utterances: &utterances,
            warnings: &[],
            me: "Marco",
            started: "2026-10-29 11:07",
            duration_s: 4001.0 - offset,
            offset,
            voices: &[],
            known: &Library::default(),
        });
        assert!(md.starts_with("Recorded 2026-10-29 11:07 · 59 min · Speaker 1, Marco\n"));
        assert!(md.contains("**Speaker 1** · 00:00\n"));
        assert!(md.contains("**Marco** · 00:08\n"));
        // Kept with the meeting (meeting.json, the history): the same
        // clock for the text the report is read from.
        let saved: Writer = serde_json::from_str(&serde_json::to_string(&writer).unwrap()).unwrap();
        assert_eq!(saved.offset(), 432.0);
        assert!(
            saved
                .text(&utterances, &[], &Library::default())
                .starts_with("**Speaker 1** · 00:00")
        );
        // A writer saved before the offset was kept: 0, as its page has it.
        let old: Writer =
            serde_json::from_str(r#"{"me":"Marco","names":[],"known":[],"previous":null}"#)
                .unwrap();
        assert_eq!(old.offset(), 0.0);
        assert_eq!(first_word(&[]), 0.0);
    }

    #[test]
    fn known_voices_take_their_names_and_numbers_go_to_the_others() {
        let voice = |speaker: u32, e: Vec<f32>| SpeakerVoice {
            channel: "system".into(),
            speaker,
            embedding: e,
            seconds: 30.0,
        };
        let voices = vec![
            voice(3, vec![1.0, 0.0, 0.0]),
            voice(0, vec![0.0, 1.0, 0.0]),
            voice(1, vec![0.0, 0.8, 0.6]),
        ];
        let mut known = Library::default();
        let print = |e: Vec<f32>| crate::voices::Print {
            embedding: e,
            seconds: 30.0,
            meeting: "m".into(),
        };
        known.add("Luca", print(vec![1.0, 0.0, 0.0]));
        known.add("Anna", print(vec![0.0, 0.0, 1.0]));
        let mut w = Writer::new("Marco", 0.0);
        let md = w.body(
            &[
                u("system", Some(3), 4.0, "Ciao Marco."),
                u("system", Some(0), 9.0, "Le vendite crescono."),
                u("system", Some(1), 12.0, "Bene."),
            ],
            &voices,
            &known,
        );
        assert!(md.contains("**Luca** · 00:04"));
        assert!(md.contains("**Speaker 1** · 00:09"));
        // 0.6 from Anna: offered, not given.
        assert!(md.contains("**Speaker 2 (Anna?)** · 00:12"));
        assert_eq!(w.labels()[0], ("system".to_string(), 3, "Luca".to_string()));
    }
}
