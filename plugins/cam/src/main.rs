use machining::{Res, ensure, job::Job, migrate, review};
use std::{env, fs, io::Write};
fn write(path: &str, text: String) -> Res<()> {
    let mut f = fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| format!("{path}: {e}"))?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}
fn id(s: &str) -> Res<u32> {
    s.parse().map_err(|_| "Enter an operation ID".into())
}
fn run(args: &[String]) -> Res<()> {
    if args == ["posts"] {
        println!("{}", serde_json::to_string_pretty(&machining::posts::registry()?.descriptors()?).map_err(|e| e.to_string())?);
        return Ok(());
    }
    let [cmd, input, rest @ ..] = args else {
        return Err("Use posts | check PROJECT.json | convert LEGACY.json NEW.json | post PROJECT.json ID NEW.nc --checked".into());
    };
    let text = fs::read_to_string(input).map_err(|e| e.to_string())?;
    if cmd == "convert"
        && let [out] = rest
    {
        let doc = migrate::convert(&serde_json::from_str(&text).map_err(|e| e.to_string())?)?;
        return write(out, serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?);
    }
    let j: Job = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    j.check()?;
    match (cmd.as_str(), rest) {
        ("check", []) => {
            println!("{} setups, {} tools", j.setups.len(), j.tools.len());
            for s in &j.setups {
                for o in &s.operations {
                    let r = review::generate(&j, o.id)?.report;
                    println!(
                        "{} / {} (ID {}) T{} - {} moves, min Z {:.4} mm, {} tabs, {}",
                        s.name,
                        o.name,
                        o.id,
                        o.tool,
                        r.moves.len(),
                        r.min[2],
                        r.tabs.len(),
                        if r.ready { "tool verified" } else { "verify tool" }
                    );
                }
            }
            Ok(())
        }
        ("post", [n, out, ok]) if ok == "--checked" => {
            let n = id(n)?;
            ensure(j.reference.is_none(), "Post a linked design inside SolidCraft so that the model can be checked")?;
            j.ready(n)?;
            write(out, review::generate(&j, n)?.nc)
        }
        _ => Err("Check the arguments. Use a new output path.".into()),
    }
}
fn main() {
    if let Err(e) = run(&env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
