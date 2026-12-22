//! A foreground save request from an explicitly submitted read-only form.
//! The guest supplies a suggested stem and a bounded ASCII program. Only
//! the native Save As dialog supplies a destination. No guest write grant.
use super::{EntryDialog, SolveApp};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Weak};

pub(super) struct Program {
    session: u64,
    document: Weak<solidcraft_engine::doc::Document>,
    form: u64,
    name: String,
    #[cfg(not(target_arch = "wasm32"))]
    bytes: Vec<u8>,
}
fn valid(stem: &str, text: &str) -> bool {
    !stem.is_empty()
        && stem.len() <= 120
        && stem.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && !text.is_empty()
        && text.len() <= 1_000_000
        && text.bytes().all(|b| matches!(b, 0x20..=0x7e | b'\n' | b'\r' | b'\t'))
}

pub(super) fn enabled(dialog: &EntryDialog) -> bool {
    dialog.read
        && !dialog.quiet
        && dialog.no_preview
        && dialog
            .plugin
            .entries
            .iter()
            .any(|entry| entry.name == dialog.entry && entry.input_schema.get("x-solidcraft-save-nc") == Some(&Value::Bool(true)))
}

impl Program {
    pub(super) fn new(session: u64, form: u64, doc: &Arc<solidcraft_engine::doc::Document>, data: &Value) -> Option<Self> {
        let stem = data["name"].as_str()?;
        let text = data["text"].as_str()?;
        valid(stem, text).then(|| Self {
            session,
            form,
            document: Arc::downgrade(doc),
            name: format!("{stem}.nc"),
            #[cfg(not(target_arch = "wasm32"))]
            bytes: text.as_bytes().to_vec(),
        })
    }
    fn current(&self, app: &SolveApp) -> bool {
        app.session.uid == self.session
            && std::ptr::eq(self.document.as_ptr(), Arc::as_ptr(&app.session.doc))
            && app.plugin_menu.dialogs.iter().any(|d| d.id == self.form && d.session == self.session)
    }
}

pub(super) fn offer(app: &mut SolveApp, ctx: &egui::Context) {
    if app.file_picker_busy() {
        return;
    }
    let Some(program) = app.plugin_menu.nc.take() else { return };
    if !program.current(app) {
        app.set_status(tr!("cam.output_changed"), true);
        return;
    }
    let name = program.name.clone();
    let wake = ctx.clone();
    app.pick_save(&name, &["nc"], move |app, path| {
        let Some(path) = path else { return };
        if !program.current(app) {
            app.set_status(tr!("cam.output_changed"), true);
            return;
        }
        if !Path::new(&path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("nc")) {
            app.set_status(tr!("cam.output_extension"), true);
            return;
        }
        write(app, wake, path, program);
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn write(app: &mut SolveApp, wake: egui::Context, path: String, program: Program) {
    use crate::starting::{Poll, Worker};
    let label = crate::display_user_path(&path).to_string();
    let worker = Worker::spawn("plugin-nc-save", wake, move || solidcraft_engine::io::write_atomic(Path::new(&path), &program.bytes, false));
    let worker = match worker {
        Ok(worker) => worker,
        Err(err) => return app.set_status(tr!("cam.output_failed", error = &err.to_string()), true),
    };
    let future = std::future::poll_fn(move |_| match worker.poll() {
        Poll::Running => std::task::Poll::Pending,
        Poll::Done(v) => std::task::Poll::Ready(v),
        Poll::Failed => std::task::Poll::Ready(Err(std::io::Error::other(tr!("ui.plugin_no_result").to_owned()))),
    });
    app.begin_file_task(future, move |app, result| match result {
        Ok(()) => {
            app.plugin_menu.dialogs.retain(|d| d.id != program.form);
            app.set_status(tr!("plugin_export.done", path = &label), false);
        }
        Err(e) => app.set_status(tr!("cam.output_failed", error = &e.to_string()), true),
    });
}
#[cfg(target_arch = "wasm32")]
fn write(app: &mut SolveApp, _wake: egui::Context, _path: String, _program: Program) {
    app.set_status(tr!("ui.plugins_desktop"), true);
}
#[cfg(test)]
mod tests {
    #[test]
    fn only_plain_stems_and_program_text() {
        assert!(super::valid("01-S2-OP1-face-T1", "G21\nM30\n"));
        for name in ["", "../other", r"D:\r", "a.exe", "a:nc"] {
            assert!(!super::valid(name, "G21"));
        }
        assert!(!super::valid("ok", "M5\0G1"));
    }
}
