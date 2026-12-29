use codebasecanvas_analyzer::{SystemGraph, discovery::RepositoryRoot};
use std::path::{Path, PathBuf};

pub struct Repository {
    pub root: RepositoryRoot,
    #[cfg(unix)]
    directory: std::fs::File,
}

#[cfg(unix)]
fn hook_path(client: &str) -> Result<(&'static str, &'static str), String> {
    match client {
        "codex" => Ok((".codex", "hooks.json")),
        "claude" => Ok((".claude", "settings.local.json")),
        _ => Err("Invalid client".into()),
    }
}

impl Repository {
    #[cfg(unix)]
    pub fn read_hook(&self, client: &str) -> Result<Option<Vec<u8>>, String> {
        use rustix::{
            fs::{Mode, OFlags, openat},
            io::Errno,
        };
        use std::io::Read;
        self.root.verify_directory(&self.directory)?;
        let (dir, name) = hook_path(client)?;
        let directory = match openat(&self.directory, dir, unix::DIR_FLAGS, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(_) => return Err(format!("Cannot safely open {dir}")),
        };
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let file = match openat(directory, name, flags, Mode::empty()) {
            Ok(fd) => std::fs::File::from(fd),
            Err(Errno::NOENT) => return Ok(None),
            Err(_) => return Err(format!("Cannot safely open {dir}/{name}")),
        };
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(format!("Expected a regular file at {dir}/{name}"));
        }
        let mut bytes = Vec::new();
        file.take(262145)
            .read_to_end(&mut bytes)
            .map_err(|_| format!("Cannot read {dir}/{name}"))?;
        if bytes.len() > 262144 {
            return Err(format!("Settings exceed 256 KiB at {dir}/{name}"));
        }
        Ok(Some(bytes))
    }

    #[cfg(unix)]
    pub fn create_hook(&self, client: &str, config: &[u8]) -> Result<(), String> {
        use std::io::Write;
        let (dir, name) = hook_path(client)?;
        self.root.verify_directory(&self.directory)?;
        unix::publish(&self.directory, dir, name, |file| file.write_all(config))
            .map_err(|e| format!("Cannot create {dir}/{name}: {e}. Existing settings are never replaced. Run init without --write to inspect the hook."))?;
        eprintln!(
            "Created {dir}/{name}. Review the command and trust settings in {client} before use."
        );
        Ok(())
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        // Capture the selected directory before resolving any symlink/canonical path.
        let before =
            std::fs::metadata(path).map_err(|_| "repository cannot be opened".to_owned())?;
        if !before.is_dir() {
            return Err("repository is not a directory".to_owned());
        }
        #[cfg(unix)]
        {
            Self::open_checked(path, &before)
        }
        #[cfg(not(unix))]
        Err("safe output requires Unix directory-relative I/O".into())
    }

    #[cfg(unix)]
    fn open_checked(path: &Path, before: &std::fs::Metadata) -> Result<Self, String> {
        use std::os::unix::fs::MetadataExt;
        let root = RepositoryRoot::open(path)?;
        let directory = rustix::fs::open(root.path(), unix::DIR_FLAGS, rustix::fs::Mode::empty())
            .map_err(|_| "repository cannot be opened safely".to_owned())?;
        let directory = std::fs::File::from(directory);
        let opened = directory
            .metadata()
            .map_err(|error| format!("repository {path:?}: {error}"))?;
        if before.dev() != opened.dev() || before.ino() != opened.ino() {
            return Err("repository changed while opening".into());
        }
        Ok(Self { root, directory })
    }

    pub fn save(&self, graph: &SystemGraph) -> Result<PathBuf, String> {
        // Validate and serialize before creating output or touching the previous snapshot.
        let json = graph
            .to_json()
            .map_err(|error| format!("graph validation: {error}"))?;
        #[cfg(unix)]
        {
            use std::io::Write;
            self.root.verify_directory(&self.directory)?;
            unix::atomic_write(&self.directory, |file| file.write_all(json.as_bytes()))
                .map_err(|error| format!("output in {:?}: {error}", self.root.path()))?;
            Ok(self.root.path().join(".codebasecanvas/graph.json"))
        }
        #[cfg(not(unix))]
        {
            let _ = json;
            Err("safe output requires Unix directory-relative I/O".into())
        }
    }
}

#[cfg(unix)]
mod unix {
    use rustix::fs::{self, AtFlags, FileType, Mode, OFlags};
    use rustix::io::Errno;
    use std::fs::File;
    use std::io;
    use std::os::fd::OwnedFd;
    use std::sync::atomic::{AtomicU64, Ordering};

    const DIRECTORY: &str = ".codebasecanvas";
    const TARGET: &str = "graph.json";
    static NEXT: AtomicU64 = AtomicU64::new(0);
    pub(super) const DIR_FLAGS: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);

    fn check_target(directory: &OwnedFd) -> io::Result<()> {
        match fs::statat(directory, TARGET, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => Ok(()),
            Ok(_) => Err(io::Error::other(
                "graph.json must be a regular file, not a symlink or directory",
            )),
            Err(Errno::NOENT) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn check_directory(root: &File, dir: &str, directory: &OwnedFd) -> io::Result<()> {
        let named = fs::statat(root, dir, AtFlags::SYMLINK_NOFOLLOW)?;
        let opened = fs::fstat(directory)?;
        if FileType::from_raw_mode(named.st_mode) != FileType::Directory
            || named.st_dev != opened.st_dev
            || named.st_ino != opened.st_ino
        {
            return Err(io::Error::other("output directory changed during save"));
        }
        Ok(())
    }

    pub(super) fn atomic_write(
        root: &File,
        write: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<()> {
        publish(root, DIRECTORY, TARGET, write)
    }

    pub(super) fn publish(
        root: &File,
        dir: &str,
        target: &str,
        write: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<()> {
        match fs::mkdirat(root, dir, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(error) => return Err(error.into()),
        }
        // All later operations use the opened directory, never re-follow a path symlink.
        let directory = fs::openat(root, dir, DIR_FLAGS, Mode::empty())?;
        check_directory(root, dir, &directory)?;
        if dir == DIRECTORY {
            check_target(&directory)?;
        }
        let mut temporary = None;
        for _ in 0..16 {
            let name = format!(
                ".graph-{}-{}.tmp",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            match fs::openat(
                &directory,
                name.as_str(),
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::RUSR | Mode::WUSR,
            ) {
                Ok(fd) => {
                    temporary = Some((name, File::from(fd)));
                    break;
                }
                Err(Errno::EXIST) => continue,
                Err(error) => return Err(error.into()),
            }
        }
        let (name, mut file) =
            temporary.ok_or_else(|| io::Error::other("temporary output names exhausted"))?;
        let result = (|| {
            check_directory(root, dir, &directory)?;
            write(&mut file)?;
            file.sync_all()?;
            check_directory(root, dir, &directory)?;
            if dir == DIRECTORY {
                check_target(&directory)?;
            }
            let named = fs::statat(&directory, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
            let opened = fs::fstat(&file)?;
            if FileType::from_raw_mode(named.st_mode) != FileType::RegularFile
                || named.st_dev != opened.st_dev
                || named.st_ino != opened.st_ino
            {
                return Err(io::Error::other("temporary output changed during save"));
            }
            if dir == DIRECTORY {
                fs::renameat(&directory, name.as_str(), &directory, target)?;
            } else {
                // Atomic create-only publication, even if another client writes first.
                fs::linkat(
                    &directory,
                    name.as_str(),
                    &directory,
                    target,
                    AtFlags::empty(),
                )?;
                fs::unlinkat(&directory, name.as_str(), AtFlags::empty())?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            if let Err(cleanup) = fs::unlinkat(&directory, name.as_str(), AtFlags::empty()) {
                return Err(io::Error::other(format!(
                    "{error}; temporary file cleanup failed: {cleanup}"
                )));
            }
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
#[path = "output_tests.rs"]
mod tests;
