//! The Paths page: step-by-step courses. Each path is a list of lessons; a lesson is a short plan
//! that runs like today's plan. A lesson counts as done once every block of it has been run, and
//! the first lesson not done yet is marked as the next one.

use crate::drill::PlanRun;
use crate::icons;
use crate::theme;
use eframe::egui;
use std::path::PathBuf;
use vc_drills::paths::{LearningPath, Progress};
use vc_drills::plan::Plan;

pub struct PathsView {
    paths: Vec<LearningPath>,
    progress: Progress,
    /// The data folder, where progress is kept (`None`: progress lives only in memory).
    data: Option<PathBuf>,
    /// The lesson running: (path id, lesson index, plan id).
    running: Option<(String, usize, String)>,
    /// Why the last lesson could not start, or progress could not be saved.
    error: Option<String>,
}

impl PathsView {
    /// The shipped paths and one for each of the singer's own song packs (`<data>/songs/<pack>/`).
    pub fn new(data: Option<PathBuf>) -> Self {
        let songs_dir = data.as_ref().map(|d| d.join("songs"));
        let (songs, problems) = vc_songs::builtin::all(songs_dir.as_deref());
        for (file, why) in &problems {
            eprintln!("vocal-coach: song {file} left out of the paths: {why}");
        }
        let mut paths = vc_drills::paths::builtin(&songs);
        let own = vc_drills::paths::for_user_packs(&songs, &paths);
        paths.extend(own);
        paths.retain(|p| !p.lessons.is_empty());
        let progress = data.as_deref().map(Progress::load).unwrap_or_default();
        Self { paths, progress, data, running: None, error: None }
    }

    /// Marks the running lesson done once its plan has run to the end.
    pub fn update(&mut self, run: Option<&PlanRun>) {
        let Some((path, lesson, plan_id)) = &self.running else { return };
        let Some(run) = run.filter(|r| &r.plan.plan_id == plan_id) else { return };
        if !run.done.iter().all(|d| *d) {
            return;
        }
        self.progress.mark_done(path, *lesson, &now());
        if let Some(d) = &self.data
            && let Err(e) = self.progress.save(d)
        {
            self.error = Some(format!("Could not save your progress: {e}"));
        }
        self.running = None;
    }

    /// The page. Returns the lesson to run when one is started.
    pub fn show(&mut self, ui: &mut egui::Ui, enabled: bool) -> Option<Plan> {
        theme::page_header(
            ui,
            "Paths",
            "Courses that build step by step. Each lesson takes a few minutes; do them in order.",
        );
        if let Some(e) = &self.error {
            theme::pill(ui, e, theme::OFF);
            ui.add_space(10.0);
        }
        let mut start = None;
        for p in &self.paths {
            let done = (0..p.lessons.len()).filter(|&k| self.progress.is_done(&p.id, k)).count();
            let next = self.progress.next(p);
            let description = format!("{} {done} of {} lessons done.", p.summary, p.lessons.len());
            theme::group(ui, &p.title, &description, |ui| {
                for (k, lesson) in p.lessons.iter().enumerate() {
                    let title = format!("{}. {}", k + 1, lesson.title);
                    let is_done = self.progress.is_done(&p.id, k);
                    let clicked = theme::row(ui, k == 0, &title, &lesson.summary, |ui| {
                        let label = if is_done { "Again" } else { "Start" };
                        let r = ui
                            .add_enabled(
                                enabled,
                                theme::secondary_button(&format!("{}  {label}", icons::PLAY)),
                            )
                            .on_disabled_hover_text("Waiting for the microphone");
                        if is_done {
                            theme::pill(ui, &format!("{}  Done", icons::CHECK), theme::GOOD);
                        } else if next == Some(k) {
                            theme::pill(ui, "Next", theme::INFO);
                        }
                        r.clicked()
                    });
                    if clicked {
                        start = Some((p.id.clone(), k));
                    }
                }
            });
        }
        let (path, k) = start?;
        self.start(&path, k)
    }

    fn start(&mut self, path: &str, k: usize) -> Option<Plan> {
        let p = self.paths.iter().find(|p| p.id == path)?;
        let text = p.lessons[k].plan_json(&p.id, k, &now());
        match vc_drills::plan::parse(&text) {
            Ok(plan) => {
                self.error = None;
                self.running = Some((p.id.clone(), k, plan.plan_id.clone()));
                Some(plan)
            }
            Err(errors) => {
                let first = errors.first().map_or(String::new(), |e| format!("{}: {}", e.path, e.message));
                self.error = Some(format!("This lesson cannot run ({first})."));
                None
            }
        }
    }
}

/// The time now in RFC 3339 with the local offset.
fn now() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lesson_is_done_once_its_whole_plan_has_run() {
        let mut v = PathsView::new(None);
        let plan = v.start("voice-basics", 0).expect("the first lesson runs");
        let n = plan.blocks.len();
        let mut run = PlanRun::for_test(plan, vec![false; n]);
        v.update(Some(&run));
        assert!(!v.progress.is_done("voice-basics", 0), "not done while blocks are left");
        run.done = vec![true; n];
        v.update(Some(&run));
        assert!(v.progress.is_done("voice-basics", 0));
        assert_eq!(v.progress.next(&v.paths[0]), Some(1));
    }
}
