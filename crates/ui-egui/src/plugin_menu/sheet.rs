//! Optional pages for schema-driven forms. All pages share one command and guard.
//! Changing page never submits, clears picks or updates the document.
use super::{EntryDialog, Field, Input, Kind, dialog_values};
use crate::tool_form::{Content, Field as Row, render};
use crate::{SolveApp, ui_kit as kit};
use serde_json::Value;
use solidcraft_theme::Tokens;

pub(super) fn spec(dialog: &EntryDialog) -> Option<&Value> {
    dialog.plugin.entries.iter().find(|e| e.name == dialog.entry)?.input_schema.get("x-solidcraft-form")
}

fn page_id(id: u64) -> egui::Id {
    egui::Id::unique(("workspace_form_page", id))
}

pub(super) fn page(ctx: &egui::Context, id: u64) -> usize {
    ctx.data(|d| d.get_temp::<usize>(page_id(id))).unwrap_or_default()
}

pub(super) struct Sheet {
    pages: Vec<(String, Vec<String>)>,
    index: usize,
    action: String,
    overlay: Option<String>,
    mask: Option<String>,
    code: Option<String>,
}

impl Sheet {
    pub(super) fn show(ui: &mut egui::Ui, dialog: &EntryDialog) -> Option<Self> {
        let config = spec(dialog)?;
        let values = dialog_values(dialog);
        let action = values["action"].as_str().unwrap_or("save").to_owned();
        let mask = config["context"].as_str().map(str::to_owned);
        let code = config["code"].as_str().map(str::to_owned);
        let pages = config["pages"]
            .as_array()
            .into_iter()
            .flatten()
            .take(8)
            .filter_map(|p| {
                let title = p["label"].as_str()?.to_owned();
                let items = p["fields"].as_array()?.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect::<Vec<_>>();
                Some((title, items))
            })
            .collect::<Vec<_>>();
        let mut index = page(ui.ctx(), dialog.id).min(pages.len().saturating_sub(1));
        let t = Tokens::get();
        // Keep the editor out of the floating scrollbar's gutter, including the end arrows.
        ui.set_max_width((ui.available_width() - t.space_12).max(t.control_height));
        if mask.is_some() && action != "save" {
            if let Some(item) = dialog.fields.iter().flatten().find(|(f, _)| Some(f.key.as_str()) == mask.as_deref())
                && let (Kind::Choice { titles: labels, .. }, Input::Choice(Some(i))) = (&item.0.kind, &item.1)
                && let Some(label) = labels.get(*i)
            {
                render(ui, [Row::content("workspace_action", Content::Heading(label))]);
            }
        } else if !pages.is_empty() {
            let options = pages.iter().map(|p| p.0.as_str()).collect::<Vec<_>>();
            let handles = options.iter().map(|s| format!("plugin_page:{s}")).collect::<Vec<_>>();
            let targets = handles.iter().map(String::as_str).collect::<Vec<_>>();
            kit::segmented(ui, &mut index, &options, kit::Segments { targets: &targets, compact: true, dense: true, ..Default::default() });
            ui.ctx().data_mut(|d| d.insert_temp(page_id(dialog.id), index));
            ui.add_space(t.space_4);
        }
        Some(Self { pages, index, action, mask, code, overlay: config["overlay"].as_str().map(str::to_owned) })
    }
    pub(super) fn accepts(&self, key: &str) -> bool {
        if self.overlay.as_deref() == Some(key) || self.mask.as_deref() == Some(key) {
            return false;
        }
        if self.mask.is_some() && self.action != "save" {
            return matches!(key, "record" | "remove" | "empty") || (self.action == "copy" && key == "name");
        }
        self.pages.iter().position(|(_, keys)| keys.iter().any(|k| k == key)).is_none_or(|i| i == self.index)
    }
    pub(super) fn value(&self, app: &SolveApp, ui: &mut egui::Ui, f: &mut Field, input: &mut Input) -> Option<bool> {
        if self.code.as_deref() == Some(&f.key)
            && let Input::Text(text) = input
        {
            let response = kit::multiline_text_field(ui, &f.label, ui.make_persistent_id(("code", &f.key)), text);
            return Some(response.changed());
        }
        let unit = match &f.kind {
            Kind::Integer { unit, .. } | Kind::Number { unit, .. } => unit.as_deref().unwrap_or_default(),
            _ => return None,
        };
        let (scale, unit) = if f.length_scale.is_some() { crate::prefs::unit_scale(&app.session.doc.units) } else { (1., unit) };
        let mut string = match input {
            Input::Integer(n) => n.to_string(),
            Input::Number(n) => format!("{:.8}", *n * scale).trim_end_matches('0').trim_end_matches('.').to_string(),
            Input::Typed(text) => text.clone(),
            _ => return None,
        };
        let title = if unit.is_empty() { f.label.clone() } else { format!("{} ({unit})", f.label) };
        let mut edited = false;
        let id = format!("plugin_field_{}", f.key);
        let target = format!("plugin_dialog:field:{}", f.key);
        let mut row = Row::tracked_text(&id, &title, &mut string, "", &mut edited).target(&target).enabled(f.enabled);
        if let Some(tip) = &f.tip {
            row = row.with_help(tip);
        }
        render(ui, [row]);
        if edited {
            // Preserve incomplete expressions so an invalid edit cannot silently use a default.
            f.required = true;
            *input = Input::Typed(string);
        }
        Some(edited)
    }
}
