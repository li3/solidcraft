// WIT is typed. Mirror the manifest's static, host-drawn table declarations.
fn names(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}
fn table(id: &str, cols: &[(&str, &str)], editable: bool) -> Node {
    Node {
        widget: Widget::Table(TableSpec {
            bind: format!("/{id}"),
            row_id: "id".into(),
            columns: cols.iter().map(|(k, l)| Column { key: k.to_string(), label: l.to_string(), unit: None }).collect(),
            select: if editable { SelectionMode::Single } else { SelectionMode::None },
            on_select: editable.then(|| "edit".into()),
            on_edit: editable.then(|| "edit".into()),
        }),
    }
}

// A plugin event has a fresh instance. Carry only the transient disclosure state in
// row handles so collapsing a setup never writes the design or pollutes undo.
fn panel(j: &Job, report: Option<&Value>, status: &str) -> Res<()> {
    paint_panel(j, report, status, "*", true)
}
fn paint_panel(j: &Job, report: Option<&Value>, status: &str, closed: &str, replace: bool) -> Res<()> {
    let mut data = Vec::new();
    let initial;
    let closed = if closed == "*" {
        let focus = j.focus.or_else(|| j.setups.first().map(|s| s.id));
        initial = j.setups.iter().filter(|s| Some(s.id) != focus).map(|s| format!("s{}", s.id)).collect::<Vec<_>>().join(".");
        initial.as_str()
    } else {
        closed
    };
    let mut next = 0;
    let mut cell = |path: String, text: String| data.push(Datum { path, value: Cell::Text(text) });
    let mut row = |level: usize, key: &str, label: String, branch: bool| -> bool {
        let show = !closed.split('.').any(|v| v == key);
        let arrow = if branch {
            if show {
                "▾  "
            } else {
                "▸  "
            }
        } else {
            ""
        };
        cell(format!("/tree/{next}/id"), format!("{key}|{closed}"));
        cell(format!("/tree/{next}/indent"), level.to_string());
        cell(format!("/tree/{next}/label"), format!("{arrow}{label}"));
        next += 1;
        show
    };
    let name =
        j.reference.as_ref().and_then(|v| v["bodies"].as_array()).and_then(|b| b.first()).and_then(|b| b["name"].as_str()).unwrap_or("Project");
    let short = |s: &str, n: usize| {
        if s.chars().count() <= n {
            s.into()
        } else {
            format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>())
        }
    };
    if row(0, "root", short(name, 22), true) {
        if row(1, "setups", format!("Setups  ({})", j.setups.len()), true) {
            if j.setups.is_empty() {
                row(2, "addsetup", "New setup".into(), false);
            }
            for s in &j.setups {
                let id = s.id;
                if row(2, &format!("s{id}"), short(&s.name, 20), true) {
                    row(3, &format!("b{id}"), format!("Stock  ·  {} mm", s.stock.z), false);
                    if row(3, &format!("g{id}"), format!("Operations  ({})", s.operations.len()), true) {
                        if s.operations.is_empty() {
                            row(4, &format!("a{id}"), "New operation".into(), false);
                        }
                        for o in &s.operations {
                            row(4, &format!("o{}", o.id), format!("{}  ·  T{}", short(&o.name, 15), o.tool), false);
                        }
                    }
                }
            }
        }
        if row(1, "tools", format!("Tool library  ({})", j.tools.len()), true) {
            if j.tools.is_empty() {
                row(2, "addtool", "New tool".into(), false);
            }
            for t in &j.tools {
                row(2, &format!("t{}", t.id), format!("T{}  {}", t.id, short(t.name.split(" · ").next().unwrap_or(&t.name), 22)), false);
            }
        }
    }
    let mut checks =
        vec![("Output".into(), status.into()), ("Setups".into(), j.setups.len().to_string()), ("Tools".into(), j.tools.len().to_string())];
    for s in &j.setups {
        for o in &s.operations {
            let state = if let Some(r) = report.and_then(|v| v["ops"].as_array()).and_then(|ops| ops.iter().find(|r| r["id"] == o.id)) {
                format!("{:.1} min", r["feed_minutes"].as_f64().unwrap_or_default())
            } else if j.tools.iter().any(|t| t.id == o.tool && t.verified) {
                "Set".into()
            } else {
                "Verify tool".into()
            };
            checks.push((format!("S{} · Op {}", s.id, o.id), state));
        }
    }
    for (i, (k, v)) in checks.into_iter().enumerate() {
        cell(format!("/limits/{i}/label"), k);
        cell(format!("/limits/{i}/value"), v);
    }
    if replace {
        clear_data("plan").map_err(|e| format!("{e:?}"))?;
    }
    set_data("plan", &data).map_err(|e| format!("{e:?}"))
}
fn toolbar(items: &[(&str, &str)]) -> Node {
    Node {
        widget: Widget::Toolbar(
            items.iter().map(|(entry, label)| ButtonSpec { entry: entry.to_string(), label: label.to_string(), icon: None }).collect(),
        ),
    }
}
impl ui_provider::Guest for Plugin {
    fn describe() -> Declarations {
        let nodes = vec![
            Node { widget: Widget::Tabs(vec![Tab { label: "Project".into(), child: 1 }, Tab { label: "Checks".into(), child: 4 }]) },
            Node { widget: Widget::Group(vec![2, 3]) },
            toolbar(&[("newsetup", "New setup"), ("newcut", "New cut"), ("newtool", "New tool")]),
            table("tree", &[("label", "CAM Browser")], true),
            Node { widget: Widget::Group(vec![5, 6]) },
            toolbar(&[("refresh", "Refresh")]),
            table("limits", &[("label", "Check"), ("value", "Result")], false),
        ];
        let panels = vec![PanelSpec {
            id: "plan".into(),
            title: "Browser".into(),
            zones: vec![DockZone::Left, DockZone::Right],
            layout: Layout { root: 0, nodes },
        }];
        let groups = vec![
            RibbonGroup { name: "Project".into(), entries: names(&["setup", "stock", "tool"]) },
            RibbonGroup { name: "Operations".into(), entries: names(&["face", "profile", "pocket", "clearing", "edge-finish"]) },
            RibbonGroup { name: "Output".into(), entries: names(&["machine", "hook", "check", "post"]) },
        ];
        let workspaces = vec![WorkspaceSpec {
            id: "cam".into(),
            name: "CAM".into(),
            icon: "ws_design".into(),
            applies_to: vec![DesignKind::Part],
            ribbon: vec![RibbonTab { name: "CAM".into(), groups }],
            panels: vec![(DockZone::Left, names(&["plan"]))],
            builtin_panels: vec![],
            on_enter: Some("enter".into()),
            on_exit: None,
        }];
        Declarations { ui_version: 1, panels, workspaces }
    }

    fn on_event(e: UiEvent) -> Result<(), PluginError> {
        let j = read().map_err(invalid)?;
        let row = e.row.as_deref().unwrap_or("");
        let (key, closed) = row.split_once('|').unwrap_or((row, ""));
        let n = key.get(1..).and_then(|s| s.parse::<u32>().ok());
        let setup_id = || -> Option<u32> {
            match key.as_bytes().first()? {
                b'o' => Some(j.operation(n?).ok()?.0.id),
                b's' | b'b' | b'g' | b'a' => Some(j.setup(n?).ok()?.id),
                _ => None,
            }
        };
        let add_op = || {
            if j.setups.is_empty() {
                return forms::open("setup", r#"{"record":"new"}"#);
            }
            if j.tools.is_empty() {
                return forms::open("tool", r#"{"record":"new"}"#);
            }
            let args = setup_id().map(|id| json!({"setup":id.to_string()})).unwrap_or_else(|| json!({}));
            forms::open("create", &args.to_string())
        };
        if key == "refresh" || e.path == "refresh" {
            return panel(&j, None, "Refreshed").map_err(invalid);
        }
        if matches!(e.event, EventKind::Press) {
            return match e.path.as_str() {
                "newsetup" => forms::open("setup", r#"{"record":"new"}"#),
                "newtool" => forms::open("tool", r#"{"record":"new"}"#),
                "newcut" => add_op(),
                _ => Ok(()),
            };
        }
        if matches!(e.event, EventKind::Select) {
            if matches!(key, "root" | "setups" | "tools") || (n.is_some() && (key.starts_with('s') || key.starts_with('g'))) {
                let mut folded = closed.split('.').filter(|s| !s.is_empty()).collect::<Vec<_>>();
                if folded.contains(&key) {
                    folded.retain(|&s| s != key);
                } else {
                    folded.push(key);
                }
                return paint_panel(&j, None, "Check paths", &folded.join("."), true).map_err(invalid);
            }
            if !key.starts_with("add") && !key.starts_with('a') {
                return Ok(());
            }
        }
        match key {
            "root" => return Ok(()),
            "addtool" | "tools" => return forms::open("tool", r#"{"record":"new"}"#),
            "addsetup" | "setups" => return forms::open("setup", r#"{"record":"new"}"#),
            _ => {}
        }
        let Some(n) = n else { return Ok(()) };
        let entry = match key.as_bytes().first() {
            Some(b's') => "setup",
            Some(b'b') => "stock",
            Some(b'g' | b'a') => return add_op(),
            Some(b'o') => j.operation(n).map_err(invalid)?.1.kind.key(),
            Some(b't') => "tool",
            _ => return Ok(()),
        };
        forms::open(entry, &json!({"record":n.to_string()}).to_string())
    }
    fn on_enter(_: String) -> Result<(), PluginError> {
        Ok(())
    }
    fn on_exit(_: String) -> Result<(), PluginError> {
        Ok(())
    }
}
