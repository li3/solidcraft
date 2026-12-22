//! Optional rows owned by the active plugin workspace. The package supplies templates.
//! The design supplies records, never command names, paths, or executable actions.
use super::{
    Actions, Arc, BTreeSet, Document, Item, Row, Rows, SolveApp, Spec, Target, Value, Weak, class, is_open, json, node_row, set_open, toggle,
};
use crate::plugin_workspaces::Workspace;

const MAX_BYTES: usize = 1 << 20;
const MAX_ROWS: usize = 2048;
const MAX_DEPTH: usize = 8;

#[derive(Default)]
pub(super) struct Cache {
    doc: Weak<Document>,
    generation: u64,
    workspace: String,
    package: String,
    roots: Arc<[Node]>,
    pub(super) selected: Option<String>,
}

#[derive(Clone)]
struct Form {
    entry: String,
    label: String,
    icon: String,
    args: Value,
    enabled: bool,
    divider: bool,
    quiet: bool,
}
struct Node {
    key: String,
    label: String,
    tip: String,
    icon: String,
    branch: bool,
    expanded: bool,
    add: bool,
    form: Option<Form>,
    menu: Vec<Form>,
    children: Vec<Node>,
    scope: Option<(bool, u32)>,
}

fn field<'a>(record: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(record, |obj, key| obj.get(key))
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => {
            s.chars().filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(128).collect()
        }
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Only substitute fields of the current record, once. Field contents stay literal.
fn expand(pattern: &Value, record: &Value) -> String {
    let mut rest = pattern.as_str().unwrap_or_default();
    let mut output = String::new();
    for _ in 0..12 {
        let Some((first, tail)) = rest.split_once('{') else { break };
        let Some((key, after)) = tail.split_once('}') else { break };
        output.extend(first.chars().take(256));
        if let Some(value) = field(record, key) {
            output.push_str(&text(value));
        }
        rest = after;
    }
    output.extend(rest.chars().take(256));
    output.chars().filter(|c| !c.is_control()).take(256).collect()
}

fn identity(value: &Value) -> Option<String> {
    let id = text(value);
    (!id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && (value.is_number() || value.as_str() == Some(&id)))
    .then_some(id)
}

struct Projector<'a> {
    plugin: &'a crate::plugins::Plugin,
    keys: BTreeSet<String>,
    left: usize,
}
impl Projector<'_> {
    fn build(&mut self, templates: &Value, source: &Value, prefix: &str, level: usize) -> Option<Vec<Node>> {
        if level > MAX_DEPTH {
            return None;
        }
        let mut result = Vec::new();
        for spec in templates.as_array()? {
            let key = identity(spec.get("key")?)?;
            let list = spec.get("each").and_then(Value::as_str);
            let records = match list {
                None => std::slice::from_ref(source),
                Some(name) => field(source, name).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(),
            };
            for (index, row) in records.iter().enumerate() {
                self.left = self.left.checked_sub(1)?;
                let row_key = match list {
                    Some(_) => format!("{prefix}/{key}/{}", identity(row.get("id")?)?),
                    None => format!("{prefix}/{key}"),
                };
                if !self.keys.insert(row_key.clone()) {
                    return None;
                }
                let choice = spec
                    .get("by")
                    .and_then(Value::as_str)
                    .and_then(|by| field(row, by))
                    .and_then(Value::as_str)
                    .and_then(|item| spec.get("variants")?.get(item));
                let attr = |name: &str| choice.and_then(|v| v.get(name)).unwrap_or(&spec[name]);
                let label = expand(attr("label"), row);
                if label.trim().is_empty() {
                    return None;
                }
                let form_for = |name: &str, option: &Value, title: &Value| -> Option<Form> {
                    let entry = self.plugin.entries.iter().find(|e| e.name == name && e.kind == solidcraft_engine::plugin::EntryKind::Command)?;
                    let properties = entry.input_schema.get("properties")?.as_object()?;
                    let quiet = properties.is_empty();
                    if quiet && (entry.effect != solidcraft_engine::plugin::Effect::Read || entry.input_schema.get("x-solidcraft-dialog")? != false) {
                        return None;
                    }
                    let mut args = json!({});
                    if let Some(param) = option.get("param").and_then(Value::as_str) {
                        if properties.get(param)?.get("type")? != "string" {
                            return None;
                        }
                        let source = option.get("from").and_then(Value::as_str).unwrap_or("id");
                        args[param] = json!(identity(row.get(source)?)?);
                    }
                    // The approved package may preset an enumerated choice. It may never tick
                    // a confirmation box or run a design/file edit on the user's behalf.
                    if let Some(choices) = option.get("choices").and_then(Value::as_object) {
                        for (param, value) in choices {
                            let allowed = properties.get(param)?.get("oneOf")?.as_array()?;
                            if !value.is_string() || !allowed.iter().any(|v| v.get("const") == Some(value)) {
                                return None;
                            }
                            args[param] = value.clone();
                        }
                    }
                    let label = if title.is_string() { expand(title, row) } else { crate::plugin_menu::command_title(self.plugin, entry) };
                    let icon =
                        option.get("menu_icon").and_then(identity).unwrap_or_else(|| crate::plugin_menu::command_icon(self.plugin, entry).to_owned());
                    let enabled = match option["needs"].as_str() {
                        Some("previous") => index > 0,
                        Some("next") => index + 1 < records.len(),
                        _ => true,
                    };
                    Some(Form { entry: entry.name.clone(), label, icon, args, enabled, divider: option["divider"] == true, quiet })
                };
                let form = attr("entry").as_str().and_then(|name| form_for(name, spec, attr("edit")));
                let mut menu = Vec::new();
                if let Some(options) = attr("menu").as_array() {
                    for option in options.iter().take(24) {
                        if let Some(item) =
                            option.get("entry").unwrap_or_else(|| attr("entry")).as_str().and_then(|name| form_for(name, option, &option["label"]))
                        {
                            menu.push(item);
                        }
                    }
                }
                let branch = spec.get("children").is_some();
                let children = if branch { self.build(&spec["children"], row, &row_key, level + 1)? } else { Vec::new() };
                let icon = identity(attr("icon")).unwrap_or_else(|| "folder".into());
                result.push(Node {
                    key: row_key,
                    label,
                    icon,
                    tip: expand(attr("tip"), row),
                    branch,
                    expanded: spec["open"] != false,
                    add: attr("add") == true,
                    form,
                    menu,
                    children,
                    scope: attr("scope").as_str().and_then(|kind| Some((kind == "setup", u32::try_from(row.get("id")?.as_u64()?).ok()?))),
                });
            }
        }
        Some(result)
    }
}

fn project(workspace: &Workspace, doc: &Document) -> Option<Vec<Node>> {
    let plugin = &workspace.plugin;
    let owner = workspace.spec.on_enter.as_ref()?;
    let entry = plugin.entries.iter().find(|e| &e.name == owner)?;
    let schema = entry.input_schema.get("x-solidcraft-browser")?.get(&workspace.spec.id)?;
    let bytes = doc.plugin_data.get(&format!("{}/data.json", plugin.id));
    let data: Value = match bytes {
        None => json!({}),
        Some(b) if b.len() <= MAX_BYTES => serde_json::from_slice(b.as_bytes()).ok()?,
        Some(_) => return None,
    };
    Projector { plugin, keys: BTreeSet::new(), left: MAX_ROWS }.build(schema, &data, &workspace.id, 0)
}

pub(super) fn show(app: &mut SolveApp, rows: &mut Rows<'_>, depth: usize, acts: &mut Actions) {
    let Some(workspace) = crate::plugin_workspaces::active_workspace(&app.plugin_workspaces) else { return };
    let cache = &mut app.tree.plugin_rows;
    if cache.workspace != workspace.id
        || cache.package != workspace.plugin.approval
        || !std::ptr::eq(cache.doc.as_ptr(), Arc::as_ptr(&app.session.doc))
    {
        cache.doc = Arc::downgrade(&app.session.doc);
        cache.generation = cache.generation.wrapping_add(1);
        cache.workspace.clone_from(&workspace.id);
        cache.package.clone_from(&workspace.plugin.approval);
        cache.roots = project(workspace, &app.session.doc).unwrap_or_default().into();
        cache.selected = None;
    }
    let roots = Arc::clone(&cache.roots);
    if roots.is_empty() {
        return;
    }
    let plugin = workspace.plugin.id.clone();
    draw(app, rows, &roots, depth, &plugin, acts);
}

fn find<'a>(roots: &'a [Node], key: &str) -> Option<&'a Node> {
    roots.iter().find_map(|n| if n.key == key { Some(n) } else { find(&n.children, key) })
}

fn current<'a>(app: &'a SolveApp, key: &str) -> Option<&'a Node> {
    let cache = &app.tree.plugin_rows;
    let workspace = crate::plugin_workspaces::active_workspace(&app.plugin_workspaces)?;
    if cache.workspace != workspace.id
        || cache.package != workspace.plugin.approval
        || !std::ptr::eq(cache.doc.as_ptr(), Arc::as_ptr(&app.session.doc))
    {
        return None;
    }
    find(&cache.roots, key)
}

pub(crate) fn items(app: &SolveApp, key: &str) -> Vec<Item> {
    let Some(node) = current(app, key) else { return Vec::new() };
    let mut result = Vec::new();
    for (index, form) in node.form.iter().chain(&node.menu).enumerate() {
        if form.divider && !result.is_empty() {
            result.push(Item::sep());
        }
        let params = json!({"key":key, "index":index, "session":app.session.uid, "revision":app.tree.plugin_rows.generation});
        result.push(Item::action("ui.workspaceRow", &form.label, &form.icon).with(params).on(form.enabled));
    }
    if node.branch && !node.children.is_empty() {
        if !result.is_empty() {
            result.push(Item::sep());
        }
        for (expand, label) in [(true, tr!("ui.browser_expand_below")), (false, tr!("ui.browser_collapse_below"))] {
            let params = json!({"key":key,"expand":expand,"session":app.session.uid,"revision":app.tree.plugin_rows.generation});
            result.push(Item::action("ui.workspaceRow", label, "folder").with(params));
        }
    }
    result
}

fn fold(app: &mut SolveApp, node: &Node, open: bool) {
    if node.branch {
        set_open(app, &node.key, node.expanded && super::rows_start_open(app), open);
        for child in &node.children {
            fold(app, child, open);
        }
    }
}

/// Shared context-menu router, also used for a detached Browser. Re-resolve the choice
/// from the approved package and active document when the user actually picks it.
pub(crate) fn run(app: &mut SolveApp, params: &Value) {
    let Some(key) = params.get("key").and_then(Value::as_str) else { return };
    if params["session"] != app.session.uid || params["revision"] != app.tree.plugin_rows.generation || current(app, key).is_none() {
        return;
    }
    let roots = Arc::clone(&app.tree.plugin_rows.roots);
    let Some(node) = find(&roots, key) else { return };
    if let Some(open) = params.get("expand").and_then(Value::as_bool) {
        fold(app, node, open);
        return;
    }
    let Some(i) = params.get("index").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()) else { return };
    if let Some(form) = node.form.iter().chain(&node.menu).nth(i)
        && let Some(plugin) = crate::plugin_workspaces::active_plugin(app).map(str::to_owned)
    {
        open_editor(app, &plugin, node, form);
    }
}

fn open_editor(app: &mut SolveApp, plugin: &str, node: &Node, form: &Form) {
    if !form.enabled {
        return;
    }
    if form.quiet {
        app.plugin_motion.focus = node.scope;
        crate::plugin_menu::workspace_button(app, plugin, &form.entry);
    } else if let Err(reason) = crate::plugin_menu::open_form(app, plugin, &form.entry, &form.args) {
        app.set_status(reason, true);
    }
}

fn draw(app: &mut SolveApp, rows: &mut Rows<'_>, nodes: &[Node], depth: usize, plugin: &str, acts: &mut Actions) {
    for node in nodes {
        let default = node.expanded && super::rows_start_open(app);
        let open = is_open(app, &node.key, default);
        let selected = app.tree.plugin_rows.selected.as_deref() == Some(&node.key);
        let hit = node_row(
            rows,
            Spec { key: &node.key, item: !node.add, class: class::WORKSPACE, ..Default::default() },
            Row {
                label: &node.label,
                name: !node.add,
                depth,
                handle: Some(&node.key),
                icon: &node.icon,
                selected,
                fold: node.branch.then_some(open),
                tip: (!node.tip.is_empty()).then_some(node.tip.as_str()),
                action: (node.add && (node.form.is_some() || !node.menu.is_empty())).then_some(("plus", &node.tip)),
                ..Default::default()
            },
        );
        if hit.fold || (hit.clicked && !hit.double && !hit.action && node.branch && node.add) {
            toggle(app, &node.key, default);
        }
        if hit.clicked || hit.action || hit.secondary.is_some() {
            app.tree.plugin_rows.selected = Some(node.key.clone());
            app.plugin_motion.pick(node.scope);
        }
        let activate = hit.double || hit.action;
        if activate && node.add && node.branch {
            set_open(app, &node.key, default, true);
        }
        if hit.secondary.is_some() || activate && node.form.is_none() {
            if let Some(at) = hit.secondary.or_else(|| hit.rect.map(|r| r.left_bottom() + egui::vec2(24., 0.))) {
                acts.menu = Some((at, Target::WorkspaceRow { key: node.key.clone() }));
            }
        } else if activate && let Some(form) = &node.form {
            open_editor(app, plugin, node, form);
        }
        if open && !node.children.is_empty() {
            draw(app, rows, &node.children, depth + 1, plugin, acts);
        }
    }
}
