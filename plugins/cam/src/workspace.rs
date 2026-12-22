// The integrated workspace uses the host Browser and has no duplicate panel.
fn names(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}
impl ui_provider::Guest for Plugin {
    fn describe() -> Declarations {
        let panels = Vec::new();
        let groups = vec![
            RibbonGroup { name: "Project".into(), entries: names(&["setup", "stock", "library"]) },
            RibbonGroup { name: "Operations".into(), entries: names(&["face", "profile", "pocket", "clearing", "edge-finish"]) },
            RibbonGroup { name: "Inspect".into(), entries: names(&["paths", "simulate"]) },
            RibbonGroup { name: "Output".into(), entries: names(&["machine", "hook", "post"]) },
        ];
        let workspaces = vec![WorkspaceSpec {
            id: "cam".into(),
            name: "CAM".into(),
            icon: "ws_design".into(),
            applies_to: vec![DesignKind::Part],
            ribbon: vec![RibbonTab { name: "CAM".into(), groups }],
            panels: vec![],
            builtin_panels: names(&["browser"]),
            on_enter: Some("enter".into()),
            on_exit: None,
        }];
        Declarations { ui_version: 1, panels, workspaces }
    }

    fn on_event(_: UiEvent) -> Result<(), PluginError> {
        Ok(())
    }
    fn on_enter(_: String) -> Result<(), PluginError> {
        Ok(())
    }
    fn on_exit(_: String) -> Result<(), PluginError> {
        Ok(())
    }
}
