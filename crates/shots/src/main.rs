use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
Shots of the CADara debug driver.

Usage:
  shots png [--scale S] FILE.raw...
      Writes FILE.png beside each raw shot, recording the scale S when given.
  shots compare [--tolerance N] [--out DIR] TIP BASE [BASE2]
      Compares every shot in the folder TIP with the shot of the same name in
      BASE (and BASE2, a second run of the base), writing difference images
      of the shots that differ to DIR (TIP/diff without --out). Exits with 0
      when every shot matches a base run, 1 when one differs from all, 2 when
      one could not be compared.
  shots run --app BIN [--out DIR] [--projects FOLDER] SCRIPT
      Runs the debug driver script SCRIPT in the app BIN with a hidden window
      and a scratch projects folder, a copy of FOLDER when given, writing into
      DIR (shots-out without --out, `{out}` in the script). The app quits
      once the script ran, saving its projects into DIR/driver/projects.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

/// Takes the value of `--name` out of `args`.
fn option(args: &mut Vec<String>, name: &str) -> Result<Option<String>, String> {
    let Some(at) = args.iter().position(|a| a == name) else {
        return Ok(None);
    };
    if at + 1 >= args.len() {
        return Err(format!("{name} needs a value.\n\n{USAGE}"));
    }
    let value = args.remove(at + 1);
    args.remove(at);
    Ok(Some(value))
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let Some((command, rest)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let mut rest = rest.to_vec();
    match command.as_str() {
        "png" => {
            let scale = option(&mut rest, "--scale")?
                .map(|s| s.parse::<f32>().map_err(|e| format!("--scale {s}: {e}.")))
                .transpose()?;
            if rest.is_empty() {
                return Err(USAGE.into());
            }
            for file in &rest {
                let path = Path::new(file);
                let mut shot = shots::Shot::read(path).map_err(|e| format!("{file}: {e}"))?;
                shot.info.scale = scale.or(shot.info.scale);
                let png = path.with_extension("png");
                shot.write_png(&png)
                    .map_err(|e| format!("{}: {e}", png.display()))?;
                println!("{} {}", png.display(), shot.describe_size());
            }
            Ok(ExitCode::SUCCESS)
        }
        "compare" => {
            let tolerance = option(&mut rest, "--tolerance")?
                .map(|s| {
                    s.parse::<u8>()
                        .map_err(|e| format!("--tolerance {s}: {e}."))
                })
                .transpose()?
                .unwrap_or(0);
            let out = option(&mut rest, "--out")?;
            let Some((tip, bases)) = rest.split_first() else {
                return Err(USAGE.into());
            };
            let tip = PathBuf::from(tip);
            let out = out.map_or_else(|| tip.join("diff"), PathBuf::from);
            let bases: Vec<PathBuf> = bases.iter().map(PathBuf::from).collect();
            let report =
                shots::compare_sets(&tip, &bases, &out, tolerance).map_err(|e| e.to_string())?;
            print!("{report}");
            Ok(ExitCode::from(report.exit_code()))
        }
        "run" => {
            let app = option(&mut rest, "--app")?.ok_or_else(|| USAGE.to_string())?;
            let out =
                PathBuf::from(option(&mut rest, "--out")?.unwrap_or_else(|| "shots-out".into()));
            let projects = option(&mut rest, "--projects")?.map(PathBuf::from);
            let [script] = rest.as_slice() else {
                return Err(USAGE.into());
            };
            std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
            let out = std::fs::canonicalize(&out).map_err(|e| format!("{}: {e}", out.display()))?;
            let text = std::fs::read_to_string(script).map_err(|e| format!("{script}: {e}"))?;
            let script = shots::script::Script::parse(&text, &out);
            shots::script::run(Path::new(&app), &script, &out, projects.as_deref())
                .map_err(|e| e.to_string())?;
            println!(
                "ran {} command files, wrote into {}",
                script.blocks.len(),
                out.display()
            );
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(USAGE.into()),
    }
}
