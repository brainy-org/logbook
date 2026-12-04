//! The meetings the app keeps once they are published: the final
//! transcript, the notes, the report, so that they can be read again,
//! their speakers renamed and their report written again
//! (`<data>/meetings/<id>.json`, the id of the pending folder they came
//! from; the notes' screenshots in `<data>/meetings/<id>/`), and its
//! audio, compressed, in `<data>/meetings/<id>.audio/` if it was kept
//! (clips.rs), for the settings' days only (`expire_audio`). The voices
//! stay in voices.rs, which keeps them for the last meetings only.
//! The CLI keeps nothing here (`Saved::keep`).
//!
//! Beside each meeting its summary (`<id>.summary`), what the list shows:
//! the list reads those only, a few hundred bytes a meeting, not every
//! transcript (`list`). A meeting on a brainy page past the settings'
//! time loses its transcript and screenshots here (`expire`): the report
//! and the screenshots are on its page, the transcript nowhere else, by
//! design (docs/decisions/2026-12-01-kept-meetings-expire.md).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, FixedOffset, Months};
use logbook_engine::protocol::{NameHint, Utterance};
use serde::{Deserialize, Serialize};

use crate::brainy::Page;
use crate::transcript::Writer;
use crate::voices::{self, Library};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Kept {
    pub id: String,
    pub title: String,
    /// RFC 3339, local time: the displayed start, at the first word
    /// (`writer`'s offset), not the meeting's first sample.
    pub started: String,
    /// From the first word to the last.
    pub duration_s: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<Page>,
    /// The speakers' labels, as the report names them, and the displayed clock's
    /// offset (`Writer::shown`).
    pub writer: Writer,
    /// The final transcript, without the words' times, on the meeting's
    /// clock: shown through `writer`.
    pub utterances: Vec<Utterance>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    /// The report's blocks on the page, replaced when it is written again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub report_blocks: Vec<String>,
    /// Why the last report could not be written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_error: Option<String>,
    /// When its transcript and screenshots were removed (`expire`), RFC
    /// 3339: what is left is its title, notes, report and page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expired: Option<String>,
    /// Names the meeting gives to speakers without one, suggested until
    /// the person names them or says no (engine report.rs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub name_hints: Vec<NameHint>,
}

/// A kept meeting as the list shows it, kept beside it (`<id>.summary`).
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub started: String,
    pub duration_s: f64,
    pub speakers: Vec<String>,
    pub page: Option<String>,
    /// Its transcript removed (`expire`).
    #[serde(default)]
    pub expired: bool,
}

impl Kept {
    /// The transcript with its speakers' labels, as the report names them.
    pub fn transcript(&self) -> String {
        self.writer.text(&self.utterances, &[], &Library::default())
    }

    /// An error for what needs the transcript, once it is removed.
    pub fn ensure_transcript(&self) -> Result<()> {
        anyhow::ensure!(
            self.expired.is_none(),
            "its transcript was removed from this computer: its report is on its brainy page"
        );
        Ok(())
    }

    fn summary(&self) -> Summary {
        Summary {
            id: self.id.clone(),
            title: self.title.clone(),
            started: self.started.clone(),
            duration_s: self.duration_s,
            speakers: self.writer.speakers().into_iter().map(|s| s.2).collect(),
            page: self.page.as_ref().map(|p| p.url.clone()),
            expired: self.expired.is_some(),
        }
    }
}

fn dir(data: &Path) -> PathBuf {
    data.join("meetings")
}

/// The screenshots of meeting `id`'s notes (shots.rs).
pub fn images(data: &Path, id: &str) -> Result<PathBuf> {
    Ok(path(data, id)?.with_extension(""))
}

/// Meeting `id`'s audio, compressed (clips.rs), while it is kept.
pub fn audio(data: &Path, id: &str) -> Result<PathBuf> {
    Ok(path(data, id)?.with_extension("audio"))
}

fn path(data: &Path, id: &str) -> Result<PathBuf> {
    // The id names a file: nothing that walks out of the folder.
    anyhow::ensure!(
        !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "{id:?} is not a meeting"
    );
    Ok(dir(data).join(format!("{id}.json")))
}

fn summary_path(data: &Path, id: &str) -> Result<PathBuf> {
    Ok(path(data, id)?.with_extension("summary"))
}

/// A file replaced whole: written beside it, then renamed over it.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
    ));
    std::fs::write(&tmp, bytes)
        .and_then(|_| std::fs::rename(&tmp, path))
        .with_context(|| format!("could not write {}", path.display()))
}

pub fn save(data: &Path, kept: &Kept) -> Result<()> {
    let mut kept = kept.clone();
    for u in &mut kept.utterances {
        u.words.clear();
    }
    std::fs::create_dir_all(dir(data))?;
    replace(&path(data, &kept.id)?, &serde_json::to_vec(&kept)?)?;
    // After the meeting: a summary older than its meeting is made again
    // by `list`, never the other way round.
    replace(
        &summary_path(data, &kept.id)?,
        &serde_json::to_vec(&kept.summary())?,
    )
}

pub fn load(data: &Path, id: &str) -> Result<Kept> {
    let path = path(data, id)?;
    let bytes = std::fs::read(&path)
        .with_context(|| format!("no meeting {id} in {}", dir(data).display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("could not read {}", path.display()))
}

/// Every kept meeting, the latest first, from their summaries: one
/// missing (a meeting kept before them), unreadable or older than its
/// meeting is made again from the meeting, once.
pub fn list(data: &Path) -> Result<Vec<Summary>> {
    let entries = match std::fs::read_dir(dir(data)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(summary) = summary(data, id)? {
            out.push(summary);
        }
    }
    out.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(out)
}

/// Meeting `id`'s summary, made again from it when it must be.
fn summary(data: &Path, id: &str) -> Result<Option<Summary>> {
    let file = summary_path(data, id)?;
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let fresh = match (modified(&file), modified(&path(data, id)?)) {
        (Some(summary), Some(meeting)) => summary >= meeting,
        _ => false,
    };
    if fresh && let Ok(summary) = serde_json::from_slice::<Summary>(&std::fs::read(&file)?) {
        return Ok(Some(summary));
    }
    let Ok(kept) = load(data, id) else {
        return Ok(None);
    };
    let summary = kept.summary();
    if let Err(error) = replace(&file, &serde_json::to_vec(&summary)?) {
        tracing::warn!("{error:#}");
    }
    Ok(Some(summary))
}

/// `expire` as of now, on this computer's clock.
pub fn expire_now(data: &Path, months: u32) -> Result<Vec<String>> {
    expire(data, months, chrono::Local::now().fixed_offset())
}

/// Removes the transcript and the screenshots of every meeting on a
/// brainy page that started more than `months` before `now`, with the
/// voices kept from it to be named (voices.rs); `months` 0 keeps them for
/// ever. A meeting on no page keeps them: here is its only copy. Reads
/// the summaries only, and each meeting it expires once. The ids expired.
pub fn expire(data: &Path, months: u32, now: DateTime<FixedOffset>) -> Result<Vec<String>> {
    if months == 0 {
        return Ok(Vec::new());
    }
    let Some(before) = now.checked_sub_months(Months::new(months)) else {
        return Ok(Vec::new());
    };
    let mut expired = Vec::new();
    for summary in list(data)? {
        let started = DateTime::parse_from_rfc3339(&summary.started).ok();
        if summary.expired || summary.page.is_none() || started.is_none_or(|s| s >= before) {
            continue;
        }
        let mut kept = load(data, &summary.id)?;
        kept.utterances.clear();
        kept.name_hints.clear();
        kept.expired = Some(now.to_rfc3339());
        voices::forget_meeting(data, &kept.id)?;
        for folder in [images(data, &kept.id)?, audio(data, &kept.id)?] {
            match std::fs::remove_dir_all(folder) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        save(data, &kept)?;
        expired.push(kept.id);
    }
    Ok(expired)
}

/// `expire_audio` as of now, on this computer's clock.
pub fn expire_audio_now(data: &Path, days: u32) -> Result<Vec<String>> {
    expire_audio(data, days, std::time::SystemTime::now())
}

/// Removes the audio of every meeting kept more than `days` before `now`
/// (its folder's time: when its last file was written, at the meeting's
/// end); `days` 0 keeps none. Whatever the meeting: the audio is a copy
/// for listening, never the record. The ids whose audio went.
pub fn expire_audio(data: &Path, days: u32, now: std::time::SystemTime) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir(data)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let age = std::time::Duration::from_secs(u64::from(days) * 86_400);
    let mut expired = Vec::new();
    for entry in entries {
        let folder = entry?.path();
        let Some(id) = folder
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".audio"))
        else {
            continue;
        };
        let kept = std::fs::metadata(&folder).and_then(|m| m.modified());
        let old = kept.map_or(true, |at| now.duration_since(at).is_ok_and(|d| d >= age));
        if days == 0 || old {
            std::fs::remove_dir_all(&folder)
                .with_context(|| format!("could not remove {}", folder.display()))?;
            expired.push(id.to_string());
        }
    }
    Ok(expired)
}

/// A data folder of its own for trashed meetings: `trash/meetings/…`.
fn trash_dir(data: &Path) -> PathBuf {
    data.join("trash")
}

/// Moves `from`'s meeting `id` (its file, its screenshots, its audio) to `to`.
fn move_meeting(from: &Path, to: &Path, id: &str) -> Result<()> {
    let file = path(from, id)?;
    let shots = images(from, id)?;
    std::fs::create_dir_all(dir(to))?;
    std::fs::rename(&file, path(to, id)?)
        .with_context(|| format!("could not move {}", file.display()))?;
    // Its summary with it, or made again where it lands.
    let _ = std::fs::rename(summary_path(from, id)?, summary_path(to, id)?);
    for (folder, there) in [(shots, images(to, id)?), (audio(from, id)?, audio(to, id)?)] {
        match std::fs::rename(&folder, there) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("could not move {}", folder.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Forgets a meeting here, with its screenshots and audio, as the app does: into
/// `<data>/trash` first, from where `restore` puts it back until `purge`
/// (or `empty_trash`, at the app's next start) removes it. Its page in
/// brainy stays.
pub fn trash(data: &Path, id: &str) -> Result<()> {
    move_meeting(data, &trash_dir(data), id)
}

/// A meeting `trash` took, back in the list.
pub fn restore(data: &Path, id: &str) -> Result<()> {
    move_meeting(&trash_dir(data), data, id)
}

/// Removes a trashed meeting for good, with the voices kept from it to
/// be named (voices.rs): a meeting deleted leaves no voice of the people
/// in it but those named, which stay known by name.
pub fn purge(data: &Path, id: &str) -> Result<()> {
    voices::forget_meeting(data, id)?;
    let trash = trash_dir(data);
    let _ = std::fs::remove_dir_all(images(&trash, id)?);
    let _ = std::fs::remove_dir_all(audio(&trash, id)?);
    let _ = std::fs::remove_file(summary_path(&trash, id)?);
    match std::fs::remove_file(path(&trash, id)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Removes every trashed meeting: those whose undo was not waited for.
pub fn empty_trash(data: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir(&trash_dir(data))) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) {
                let _ = voices::forget_meeting(data, id);
            }
        }
    }
    let _ = std::fs::remove_dir_all(trash_dir(data));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meeting_is_kept_listed_and_forgotten() {
        let data = std::env::temp_dir().join(format!("logbook-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let mut writer = Writer::new("Marco", 0.0);
        let utterances = vec![Utterance {
            channel: "system".into(),
            speaker: Some(0),
            start: 4.0,
            end: 5.0,
            text: "Ciao.".into(),
            words: Vec::new(),
        }];
        writer.body(&utterances, &[], &Library::default());
        let kept = Kept {
            id: "20261027-091500".into(),
            title: "Weekly".into(),
            started: "2026-10-27T09:15:00+01:00".into(),
            duration_s: 5.0,
            page: None,
            writer,
            utterances,
            warnings: Vec::new(),
            notes: "- budget".into(),
            report: None,
            report_blocks: Vec::new(),
            report_error: None,
            expired: None,
            name_hints: Vec::new(),
        };
        save(&data, &kept).unwrap();
        let listed = list(&data).unwrap();
        assert_eq!(listed[0].speakers, ["Speaker 1"]);
        let mut loaded = load(&data, &kept.id).unwrap();
        assert!(loaded.transcript().starts_with("**Speaker 1** · 00:04"));
        assert!(loaded.writer.rename("Speaker 1", "Luca"));
        assert!(loaded.transcript().starts_with("**Luca** · 00:04"));
        assert!(load(&data, "../x").is_err());
        trash(&data, &kept.id).unwrap();
        assert!(list(&data).unwrap().is_empty());
        restore(&data, &kept.id).unwrap();
        assert_eq!(list(&data).unwrap().len(), 1);
        // Its speakers' voices, kept to be named, go with it for good.
        let heard = data.join("voices").join(format!("{}.json", kept.id));
        std::fs::create_dir_all(heard.parent().unwrap()).unwrap();
        std::fs::write(&heard, "{}").unwrap();
        trash(&data, &kept.id).unwrap();
        assert!(heard.exists());
        purge(&data, &kept.id).unwrap();
        assert!(restore(&data, &kept.id).is_err());
        assert!(!heard.exists());
        // Or at the next start, for one whose undo was not waited for.
        std::fs::write(&heard, "{}").unwrap();
        save(&data, &kept).unwrap();
        trash(&data, &kept.id).unwrap();
        empty_trash(&data);
        assert!(!heard.exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    fn meeting(id: &str, started: &str, page: bool) -> Kept {
        Kept {
            id: id.into(),
            title: "Weekly".into(),
            started: started.into(),
            duration_s: 5.0,
            page: page.then(|| Page {
                id: "p".into(),
                url: "https://brainy/p".into(),
                collection: None,
                transcript: None,
            }),
            writer: Writer::new("Marco", 0.0),
            utterances: vec![Utterance {
                channel: "system".into(),
                speaker: Some(0),
                start: 4.0,
                end: 5.0,
                text: "Ciao.".into(),
                words: Vec::new(),
            }],
            warnings: Vec::new(),
            notes: "![](shot-1.png)".into(),
            report: Some("## Summary".into()),
            report_blocks: Vec::new(),
            report_error: None,
            expired: None,
            name_hints: Vec::new(),
        }
    }

    fn folder(name: &str) -> PathBuf {
        let data = std::env::temp_dir().join(format!("logbook-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        data
    }

    #[test]
    fn the_list_reads_summaries_and_makes_missing_ones() {
        let data = folder("summaries");
        save(
            &data,
            &meeting("20261027-091500", "2026-10-27T09:15:00+01:00", false),
        )
        .unwrap();
        let file = summary_path(&data, "20261027-091500").unwrap();
        assert!(file.exists());
        // A meeting kept before summaries: made at the first list.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(list(&data).unwrap()[0].title, "Weekly");
        assert!(file.exists());
        // A summary that no longer reads is made again too.
        std::fs::write(&file, "{").unwrap();
        assert_eq!(list(&data).unwrap()[0].title, "Weekly");
        // It goes to the trash and back with its meeting.
        trash(&data, "20261027-091500").unwrap();
        assert!(!file.exists() && list(&data).unwrap().is_empty());
        restore(&data, "20261027-091500").unwrap();
        assert!(file.exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_audio_goes_after_its_days_or_with_its_meeting() {
        let data = folder("audio");
        let kept = meeting("20261127-090000", "2026-11-27T09:00:00+01:00", false);
        save(&data, &kept).unwrap();
        let folder = audio(&data, &kept.id).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("mic-0.lbo"), "x").unwrap();
        // It goes to the trash and back with its meeting, and for good
        // with it.
        trash(&data, &kept.id).unwrap();
        assert!(!folder.exists());
        restore(&data, &kept.id).unwrap();
        assert!(folder.join("mic-0.lbo").exists());
        let now = std::time::SystemTime::now();
        let later = |days: u64| now + std::time::Duration::from_secs(days * 86_400);
        assert!(expire_audio(&data, 7, later(6)).unwrap().is_empty());
        assert_eq!(
            expire_audio(&data, 7, later(8)).unwrap(),
            std::slice::from_ref(&kept.id)
        );
        assert!(!folder.exists());
        // Its meeting stays whole.
        assert_eq!(load(&data, &kept.id).unwrap().utterances.len(), 1);
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(expire_audio(&data, 0, now).unwrap().len(), 1);
        std::fs::create_dir_all(&folder).unwrap();
        trash(&data, &kept.id).unwrap();
        purge(&data, &kept.id).unwrap();
        assert!(!audio(&trash_dir(&data), &kept.id).unwrap().exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_published_meeting_past_its_time_keeps_its_report_only() {
        let data = folder("expire");
        let old = meeting("20251001-090000", "2025-10-01T09:00:00+02:00", true);
        let unpublished = meeting("20251002-090000", "2025-10-02T09:00:00+02:00", false);
        let recent = meeting("20261120-090000", "2026-11-20T09:00:00+01:00", true);
        for kept in [&old, &unpublished, &recent] {
            save(&data, kept).unwrap();
            let shots = images(&data, &kept.id).unwrap();
            std::fs::create_dir_all(&shots).unwrap();
            std::fs::write(shots.join("shot-1.png"), "png").unwrap();
        }
        let heard = data.join("voices").join(format!("{}.json", old.id));
        std::fs::create_dir_all(heard.parent().unwrap()).unwrap();
        std::fs::write(&heard, "{}").unwrap();
        let now = DateTime::parse_from_rfc3339("2026-12-01T10:00:00+01:00").unwrap();

        assert!(expire(&data, 0, now).unwrap().is_empty());
        assert_eq!(
            expire(&data, 12, now).unwrap(),
            std::slice::from_ref(&old.id)
        );
        let kept = load(&data, &old.id).unwrap();
        assert!(kept.utterances.is_empty() && kept.expired.is_some());
        assert_eq!(kept.report.as_deref(), Some("## Summary"));
        assert!(kept.page.is_some() && kept.ensure_transcript().is_err());
        assert!(!images(&data, &old.id).unwrap().exists());
        assert!(!heard.exists());
        let listed = list(&data).unwrap();
        assert!(listed.iter().find(|s| s.id == old.id).unwrap().expired);
        // Its only copy, or not old enough: untouched.
        for id in [&unpublished.id, &recent.id] {
            assert_eq!(load(&data, id).unwrap().utterances.len(), 1);
            assert!(images(&data, id).unwrap().join("shot-1.png").exists());
        }
        // Once only.
        assert!(expire(&data, 12, now).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&data);
    }
}
