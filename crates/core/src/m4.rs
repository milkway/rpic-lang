//! m4 in front of pic: `CompileOptions::m4` expands the source with
//! [rm4](https://crates.io/crates/rm4) (GNU m4 compatible) before it is
//! parsed — what `m4 -I … svg.m4 fig.m4 | rpic` does, in one process, for
//! Circuit_macros sources.
//!
//! The options are plain data and always there; the expansion itself needs
//! the `m4` cargo feature. Without it, asking for m4 is an
//! `invalid_options` error, never a silent pass-through.
//!
//! What m4 may touch is decided here, not by the source: files come from
//! [`M4Options::files`] first and then from the file system under the
//! compilation's [`IncludePolicy`](crate::IncludePolicy); `syscmd` and
//! `esyscmd` run nothing and `mkstemp` creates nothing.

use std::path::PathBuf;

/// How the source is expanded by m4 before pic sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct M4Options {
    /// m4's `-I`: directories searched by `include` and by [`inputs`]
    /// (the Circuit_macros directory, usually). A relative one is taken
    /// from [`CompileOptions::base`](crate::CompileOptions::base). Under
    /// `IncludePolicy::SandboxedToBase` these directories are readable too:
    /// they come from the embedder, not from the source.
    ///
    /// [`inputs`]: M4Options::inputs
    pub include_dirs: Vec<PathBuf>,
    /// Files given as text, by the name `include` asks for. They are looked
    /// at before the file system, and are the only files there are under
    /// `IncludePolicy::Deny` and on targets without a file system.
    pub files: Vec<(String, Vec<u8>)>,
    /// Files processed before the source, in order: the configuration
    /// (`svg.m4`) and any macro library, found like `include` finds them.
    pub inputs: Vec<String>,
    /// m4's `-D`: macros defined before anything is read.
    pub defines: Vec<(String, String)>,
    /// What m4's diagnostics call the source. Default `stdin`.
    pub source_name: Option<String>,
    /// How many macro calls the expansion may make; `None` for no limit.
    /// m4 can loop for ever: set this for source that is not trusted.
    pub call_limit: Option<u64>,
}

/// The result of an expansion that did not fail.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expansion {
    /// The pic text.
    pub text: String,
    /// What m4 reported without failing (warnings), one line each.
    pub warnings: Vec<crate::Diagnostic>,
}

/// Expand `src` as [`CompileOptions::m4`](crate::CompileOptions::m4) says.
/// `Ok(None)` when the options do not ask for m4.
pub fn expand(
    src: &str,
    opts: &crate::CompileOptions,
) -> Result<Option<Expansion>, crate::CompileError> {
    let Some(m4) = &opts.m4 else {
        return Ok(None);
    };
    imp::expand(src, m4, opts).map(Some)
}

fn failure(kind: &str, message: String) -> crate::CompileError {
    crate::CompileError {
        info: Box::new(crate::Diagnostic::new(kind, message.clone())),
        message,
    }
}

#[cfg(not(feature = "m4"))]
mod imp {
    use super::*;

    pub fn expand(
        _src: &str,
        _m4: &M4Options,
        _opts: &crate::CompileOptions,
    ) -> Result<Expansion, crate::CompileError> {
        Err(failure(
            "invalid_options",
            "m4 was asked for, but this build of rpic has no m4 (cargo feature `m4`)".into(),
        ))
    }
}

#[cfg(feature = "m4")]
mod imp {
    use super::*;
    use crate::IncludePolicy;
    use std::path::Path;

    /// The only world m4 sees.
    struct Host<'a> {
        m4: &'a M4Options,
        base: Option<&'a Path>,
        policy: IncludePolicy,
        /// canonical directories a sandboxed read must stay inside
        roots: Vec<PathBuf>,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    }

    impl Host<'_> {
        fn on_disk(&self, name: &str) -> PathBuf {
            let p = Path::new(name);
            match self.base {
                Some(base) if p.is_relative() => base.join(p),
                _ => p.to_path_buf(),
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        fn read_disk(&self, name: &str) -> Result<Vec<u8>, String> {
            let message = |e: std::io::Error| {
                let s = e.to_string();
                match s.find(" (os error") {
                    Some(i) => s[..i].to_string(),
                    None => s,
                }
            };
            let path = self.on_disk(name);
            match self.policy {
                IncludePolicy::Deny => Err("file includes are disabled".into()),
                IncludePolicy::Unrestricted => std::fs::read(path).map_err(message),
                IncludePolicy::SandboxedToBase => {
                    let real = path.canonicalize().map_err(message)?;
                    if self.roots.iter().any(|r| real.starts_with(r)) {
                        std::fs::read(real).map_err(message)
                    } else {
                        Err("outside the directories m4 may read".into())
                    }
                }
            }
        }

        #[cfg(target_arch = "wasm32")]
        fn read_disk(&self, _name: &str) -> Result<Vec<u8>, String> {
            Err("No such file or directory".into())
        }
    }

    impl rm4::Host for Host<'_> {
        fn read_file(&mut self, name: &str) -> Result<Vec<u8>, String> {
            if let Some((_, data)) = self.m4.files.iter().find(|(n, _)| n == name) {
                return Ok(data.clone());
            }
            self.read_disk(name)
        }
        fn run_command(&mut self, _command: &[u8], _capture: bool) -> Option<(Vec<u8>, i32)> {
            None
        }
        fn make_temp(&mut self, _template: &[u8]) -> Result<Vec<u8>, String> {
            Err("Operation not permitted".into())
        }
        fn stderr(&mut self, text: &[u8]) {
            self.stderr.extend_from_slice(text);
        }
        fn stdout(&mut self, text: &[u8]) {
            self.stdout.extend_from_slice(text);
        }
    }

    pub fn expand(
        src: &str,
        m4: &M4Options,
        opts: &crate::CompileOptions,
    ) -> Result<Expansion, crate::CompileError> {
        let base = opts.base.as_deref();
        let mut roots = Vec::new();
        if opts.includes == IncludePolicy::SandboxedToBase {
            let dirs = base.into_iter().map(Path::to_path_buf).chain(
                m4.include_dirs
                    .iter()
                    .map(|d| base.map_or_else(|| d.clone(), |b| b.join(d))),
            );
            roots.extend(dirs.filter_map(|d| d.canonicalize().ok()));
        }
        let mut host = Host {
            m4,
            base,
            policy: opts.includes,
            roots,
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        let name = m4.source_name.as_deref().unwrap_or("stdin");
        let options = rm4::Options {
            include_dirs: m4
                .include_dirs
                .iter()
                .map(|d| d.to_string_lossy().into_owned())
                .collect(),
            call_limit: m4.call_limit.unwrap_or(0),
            program: "m4".into(),
            ..rm4::Options::default()
        };
        let status = {
            let mut p = rm4::Processor::new(&mut host, &options);
            for (name, value) in &m4.defines {
                p.define(name, value);
            }
            for input in &m4.inputs {
                // a missing input is reported by m4 and fails the run
                let _ = p.process_file(input);
            }
            p.process(name, src.as_bytes());
            p.finish()
        };
        let reports = String::from_utf8_lossy(&host.stderr).into_owned();
        if status != 0 {
            let message = match reports.trim_end() {
                "" => format!("m4 failed with status {status}"),
                text => text.to_string(),
            };
            let mut error = failure("m4", message);
            // the first report that names a line of the source gives the place
            if let Some(line) = reports.lines().find_map(|l| line_in(l, name)) {
                error.info.line = Some(line);
            }
            return Err(error);
        }
        let warnings = reports
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                let mut d = crate::Diagnostic::new("m4", l.to_string());
                d.line = line_in(l, name);
                d
            })
            .collect();
        Ok(Expansion {
            text: String::from_utf8_lossy(&host.stdout).into_owned(),
            warnings,
        })
    }

    /// The line in `m4:NAME:LINE: …`, when NAME is the source.
    fn line_in(report: &str, name: &str) -> Option<u32> {
        let rest = report.strip_prefix("m4:")?.strip_prefix(name)?;
        let rest = rest.strip_prefix(':')?;
        rest[..rest.find(':')?].parse().ok()
    }
}

#[cfg(all(test, feature = "m4"))]
mod tests {
    use super::*;
    use crate::{CompileOptions, IncludePolicy};

    fn opts(m4: M4Options, includes: IncludePolicy) -> CompileOptions {
        CompileOptions {
            m4: Some(m4),
            includes,
            ..Default::default()
        }
    }

    #[test]
    fn expands_before_parsing() {
        let o = opts(M4Options::default(), IncludePolicy::Deny);
        let d = crate::compile_with_diagnostics("define(`b', `box')dnl\nb; b\n", &o).unwrap();
        assert_eq!(d.shapes.len(), 2);
        assert!(d.warnings.is_empty());
    }

    #[test]
    fn files_given_as_text_work_without_a_file_system() {
        let m4 = M4Options {
            files: vec![("lib/shapes.m4".into(), b"define(`b', `box wid W')".to_vec())],
            include_dirs: vec!["lib".into()],
            inputs: vec!["shapes.m4".into()],
            defines: vec![("W".into(), "2".into())],
            ..Default::default()
        };
        let o = opts(m4, IncludePolicy::Deny);
        let e = expand("b\n", &o).unwrap().unwrap();
        assert_eq!(e.text, "box wid 2\n");
        // and nothing else can be read
        let e = expand("include(`/etc/hosts')\n", &o).unwrap_err();
        assert_eq!(e.info.kind, "m4");
        assert!(e.message.contains("file includes are disabled"), "{e:?}");
        assert_eq!(e.info.line, Some(1));
    }

    #[test]
    fn the_sandbox_reads_the_base_and_the_include_directories_only() {
        let root = std::env::temp_dir().join(format!("rpic-m4-core-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        for d in ["base", "lib", "other"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
            std::fs::write(root.join(d).join(format!("{d}.m4")), format!("from-{d}")).unwrap();
        }
        let m4 = M4Options {
            include_dirs: vec![root.join("lib")],
            ..Default::default()
        };
        let mut o = opts(m4, IncludePolicy::SandboxedToBase);
        o.base = Some(root.join("base"));
        let text = |src: &str| expand(src, &o).map(|e| e.unwrap().text);
        assert_eq!(text("include(`base.m4')").unwrap(), "from-base");
        assert_eq!(text("include(`lib.m4')").unwrap(), "from-lib");
        let outside = format!("include(`{}')", root.join("other/other.m4").display());
        let e = text(&outside).unwrap_err();
        assert!(e.message.contains("outside the directories"), "{e:?}");
        let e = text("include(`../other/other.m4')").unwrap_err();
        assert!(e.message.contains("outside the directories"), "{e:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn warnings_ride_on_the_drawing_and_a_call_limit_stops_a_loop() {
        let o = opts(M4Options::default(), IncludePolicy::Deny);
        let d = crate::compile_with_diagnostics("box wid len(`a', `b')\n", &o).unwrap();
        assert_eq!(d.warnings.len(), 1);
        assert_eq!(d.warnings[0].kind, "m4");
        assert_eq!(d.warnings[0].line, Some(1));

        let m4 = M4Options {
            call_limit: Some(1000),
            ..Default::default()
        };
        let o = opts(m4, IncludePolicy::Deny);
        let e = expand("define(`f', `f')f\n", &o).unwrap_err();
        assert_eq!(e.info.kind, "m4");
    }
}

#[cfg(all(test, not(feature = "m4")))]
mod tests {
    #[test]
    fn asking_for_m4_without_the_feature_is_an_error() {
        let o = crate::CompileOptions {
            m4: Some(Default::default()),
            ..Default::default()
        };
        let e = crate::compile_with_diagnostics("box\n", &o).unwrap_err();
        assert_eq!(e.info.kind, "invalid_options");
    }
}
