//! From a request to the mounts and the rules of its sandbox.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ruvi_plugin_sdk::services::{Mount, SandboxRequest};

use super::super::places::Place;
use super::super::{DEVICE_READ_PATHS, LOADER_DIRS, PROC_SELF, SYSTEM_READ_DIRS, SandboxPolicy};
use super::grants::{Found, NotGranted, Right, ServiceGrants, depth, plain};
use super::{ChildRules, TRAMPOLINE_DIR};

/// Most paths and mounts in one request. Each is an open file in Ruvi while
/// the sandbox starts.
pub const MAX_PATHS: usize = 256;
/// System folder that a service may never cover, beside [`LOADER_DIRS`]: the
/// loader reads its configuration there.
const LOADER_CONFIG_DIR: &str = "/etc";
/// A system folder that isn't mounted on its own: programs there can belong
/// to the user, and Ruvi loads nothing from it.
const OPTIONAL_DIR: &str = "/opt";
/// Places that only the sandbox itself fills, and what holds them.
const RESERVED: &[&str] = &["/", "/proc", "/dev", "/nix", TRAMPOLINE_DIR];

/// A sandbox that has no more than its service.
#[derive(Clone, Debug)]
pub struct ChildSandbox {
    /// What the service asked to see, parents first.
    pub(super) mounts: Vec<ChildMount>,
    /// What covers something in the system's folders, parents first.
    pub(super) system_covers: Vec<ChildMount>,
    /// The rules of the trampoline.
    pub(super) policy: SandboxPolicy,
    pub(super) program: String,
    pub(super) args: Vec<String>,
    pub(super) working_dir: PathBuf,
}

#[derive(Clone, Debug)]
pub(super) struct ChildMount {
    pub dest: PathBuf,
    pub show: Show,
}

#[derive(Clone, Debug)]
pub(super) enum Show {
    Place {
        place: Place,
        write: bool,
    },
    /// An empty folder.
    Nothing,
}

/// A mount of the request, with its source found.
struct Asked<'a> {
    dest: &'a Path,
    /// `None` for an empty folder.
    source: Option<Found>,
    write: bool,
}

impl ServiceGrants {
    /// The sandbox `request` asks for.
    ///
    /// # Errors
    /// [`NotGranted`] for anything the service doesn't have itself.
    pub fn plan(&self, request: &SandboxRequest) -> Result<ChildSandbox, NotGranted> {
        check_texts(request)?;
        plain(&request.working_dir)?;
        let asked = request.mounts.iter().map(|mount| self.find_mount(mount));
        let asked = asked.collect::<Result<Vec<_>, _>>()?;
        check_nested_covers(&asked)?;
        let mut plan = Plan {
            grants: self,
            asked: &asked,
            own: BTreeMap::new(),
            policy: SandboxPolicy {
                require_landlock: true,
                child: Some(ChildRules {
                    limits: request.limits,
                    loopback: request.loopback,
                    env: request.env.clone(),
                    read_only: Vec::new(),
                }),
                ..SandboxPolicy::default()
            },
        };
        plan.policy.read = plan.paths(&request.read, Right::Read)?;
        plan.policy.execute = plan.paths(&request.execute, Right::Run)?;
        plan.policy.write = plan.paths(&request.write, Right::Write)?;
        plan.policy.listen_local = plan.paths(&request.sockets, Right::Listen)?;
        plan.check_rights_below()?;
        let (mounts, system_covers) = plan.mounts()?;
        Ok(ChildSandbox {
            mounts,
            system_covers,
            policy: plan.policy,
            program: request.program.clone(),
            args: request.args.clone(),
            working_dir: request.working_dir.clone(),
        })
    }

    fn find_mount<'a>(&self, mount: &'a Mount) -> Result<Asked<'a>, NotGranted> {
        let dest = mount.dest.as_path();
        plain(dest)?;
        let reserved = || NotGranted::Reserved(dest.to_path_buf());
        let of_the_sandbox = |place: &&str| {
            let place = Path::new(place);
            place.starts_with(dest) || (place != Path::new("/") && dest.starts_with(place))
        };
        if is_system(dest) {
            // What is protected in a writable folder is only mounted outside
            // the system's folders.
            if mount.write {
                return Err(reserved());
            }
            check_system_cover(dest, mount.source.is_none())?;
        } else if RESERVED.iter().any(of_the_sandbox) {
            return Err(reserved());
        }
        let Some(path) = &mount.source else {
            return Ok(Asked {
                dest,
                source: None,
                write: false,
            });
        };
        let right = if mount.write {
            Right::Write
        } else {
            Right::Read
        };
        let source = self.find(path, right)?;
        Ok(Asked {
            dest,
            source: Some(source.ok_or_else(|| NotGranted::Missing(path.clone()))?),
            // A device can't be used through a mount, only cover a file.
            write: mount.write && !path.starts_with("/dev"),
        })
    }
}

/// A sandbox being planned.
struct Plan<'a> {
    grants: &'a ServiceGrants,
    asked: &'a [Asked<'a>],
    /// Paths shown where they are.
    own: BTreeMap<PathBuf, (Found, bool)>,
    policy: SandboxPolicy,
}

impl Plan<'_> {
    /// The rules for `paths`, which the request lists with `right`. Those that
    /// no mount of the request shows are added to `own`.
    fn paths(&mut self, paths: &[PathBuf], right: Right) -> Result<Vec<PathBuf>, NotGranted> {
        let mut rules = Vec::new();
        for path in paths {
            if rules.contains(path) {
                continue;
            }
            if right == Right::Read && is_kernels_to_read(path) {
                rules.push(path.clone());
                continue;
            }
            let Some(found) = self.find(path, right)? else {
                continue;
            };
            if !path.starts_with("/dev") {
                self.policy.places.insert(path.clone(), found.place);
            }
            rules.push(path.clone());
        }
        Ok(rules)
    }

    /// Finds what the program will see at `path`. `None` when that is nothing.
    fn find(&mut self, path: &Path, right: Right) -> Result<Option<Found>, NotGranted> {
        plain(path)?;
        let over = || {
            self.asked
                .iter()
                .filter(|mount| path.starts_with(mount.dest))
        };
        if over().any(|mount| mount.source.is_none()) {
            return Ok(None);
        }
        let refused = || NotGranted::Path {
            right,
            path: path.to_path_buf(),
        };
        if let Some(mount) = over().max_by_key(|mount| depth(mount.dest))
            && let Some(source) = &mount.source
        {
            let below = path.strip_prefix(mount.dest).unwrap_or(path);
            let shown = if below.as_os_str().is_empty() {
                source.real.clone()
            } else {
                source.real.join(below)
            };
            return self.grants.find(&shown, right).map_err(|_| refused());
        }
        let Some(found) = self.grants.find(path, right)? else {
            return Ok(None);
        };
        let write = right == Right::Write;
        if is_system(path) {
            // Always there, and never writable.
            return if write {
                Err(refused())
            } else {
                Ok(Some(found))
            };
        }
        let device = path.starts_with("/dev");
        if !device && right != Right::Listen {
            let own = self.own.entry(path.to_path_buf());
            own.and_modify(|(_, writes)| *writes |= write)
                .or_insert((found.clone(), write));
        }
        Ok(Some(found))
    }

    /// Everything to mount: what the service asked for, and what covers the
    /// system's folders.
    fn mounts(&mut self) -> Result<(Vec<ChildMount>, Vec<ChildMount>), NotGranted> {
        let mut shown = BTreeMap::new();
        let mut writable = Vec::new();
        for (path, (found, write)) in &self.own {
            // Already there with its parent, and maybe behind a link, where
            // nothing can be mounted.
            let covered = self.own.keys().any(|o| o != path && path.starts_with(o));
            if *write || !covered {
                shown.insert(path.clone(), show(found, *write));
            }
            if *write {
                writable.push((path.as_path(), found));
            }
        }
        let mut hidden = Vec::new();
        let mut covers = Vec::new();
        for mount in self.asked {
            let dest = mount.dest.to_path_buf();
            let show = match &mount.source {
                Some(found) => show(found, mount.write),
                None => Show::Nothing,
            };
            if is_system(&dest) {
                covers.push(ChildMount { dest, show });
            } else if matches!(show, Show::Nothing) {
                hidden.push(ChildMount { dest, show });
            } else {
                shown.insert(dest, show);
            }
            if let (Some(found), true) = (&mount.source, mount.write) {
                writable.push((mount.dest, found));
            }
        }
        let mut holders = Vec::new();
        let mut kept = Vec::new();
        for (dest, found) in writable {
            let protected = self.grants.protected_in(&found.real, dest)?;
            if protected.is_empty() {
                continue;
            }
            // Moved in between, the read-only mount would miss it.
            if self.can_move(dest) {
                return Err(NotGranted::HoldsProtected(dest.to_path_buf()));
            }
            holders.push(dest);
            for (name, place) in protected {
                let path = dest.join(name);
                if shown.contains_key(&path) {
                    continue;
                }
                if !hidden.iter().any(|mount| path.starts_with(&mount.dest)) {
                    kept.push((path.clone(), place.clone()));
                }
                let write = false;
                shown.insert(path, Show::Place { place, write });
            }
        }
        // Folders with something protected go first, with what is around them:
        // no link of the service's is there yet to lead another mount to
        // them before the protected part is read-only.
        let first = |mount: &ChildMount| {
            let dest = &mount.dest;
            let mut holders = holders.iter();
            holders.any(|holder| holder.starts_with(dest) || dest.parent() == Some(holder))
        };
        let shown = shown.into_iter();
        let shown = shown.map(|(dest, show)| ChildMount { dest, show });
        let mut mounts: Vec<ChildMount> = shown.collect();
        mounts.sort_by_key(|mount| (!first(mount), depth(&mount.dest)));
        for list in [&mut hidden, &mut covers] {
            list.sort_by_key(|mount| depth(&mount.dest));
        }
        mounts.append(&mut hidden);
        // The trampoline looks at the result once more.
        for (path, place) in kept {
            self.policy.places.insert(path.clone(), place);
            if let Some(child) = &mut self.policy.child {
                child.read_only.push(path);
            }
        }
        Ok((mounts, covers))
    }

    /// Everything that is mounted, and where.
    fn sources(&self) -> impl Iterator<Item = (&Path, &Found, bool)> {
        let own = self.own.iter();
        let own = own.map(|(path, (found, write))| (path.as_path(), found, *write));
        let asked = self.asked.iter();
        own.chain(asked.filter_map(|m| Some((m.dest, m.source.as_ref()?, m.write))))
    }

    /// A rule on a folder holds for everything mounted in it. So what is
    /// mounted where programs may run, or sockets be created, needs that right
    /// too. One whose place the service can change may end up anywhere.
    fn check_rights_below(&self) -> Result<(), NotGranted> {
        let policy = &self.policy;
        for (dest, found, write) in self.sources() {
            // Nothing in a device can run.
            if found.real.starts_with("/dev") {
                continue;
            }
            let anywhere = self.can_move(dest);
            for (rules, right) in [
                (&policy.execute, Right::Run),
                (&policy.listen_local, Right::Listen),
            ] {
                if right == Right::Listen && !write {
                    continue;
                }
                let reached = rules.iter().any(|rule| anywhere || dest.starts_with(rule));
                if reached && !self.grants.allows(&found.real, right) {
                    let path = dest.to_path_buf();
                    return Err(NotGranted::Path { right, path });
                }
            }
        }
        Ok(())
    }

    /// Whether the service could move the mount point `dest`, because it is
    /// inside another mount with a folder that the service may change.
    fn can_move(&self, dest: &Path) -> bool {
        self.sources().any(|(outer, found, _)| {
            let below = dest.strip_prefix(outer);
            below.is_ok_and(|below| self.grants.can_move(&found.real, below))
        })
    }
}

fn show(found: &Found, write: bool) -> Show {
    Show::Place {
        place: found.place.clone(),
        write,
    }
}

/// The system's folders that every sandbox mounts by itself.
pub(super) fn system_dirs() -> impl Iterator<Item = &'static Path> {
    let own = SYSTEM_READ_DIRS.iter().filter(|dir| **dir != OPTIONAL_DIR);
    own.map(Path::new)
}

pub(super) fn is_system(path: &Path) -> bool {
    system_dirs().any(|dir| path.starts_with(dir))
}

fn is_kernels_to_read(path: &Path) -> bool {
    let devices = DEVICE_READ_PATHS.iter().chain([&PROC_SELF]);
    devices.into_iter().any(|dev| path == Path::new(dev))
}

/// Refuses a mount inside another one in the system's folders. They come after
/// the trampoline, and a link in the outer one would lead the inner one to it.
fn check_nested_covers(asked: &[Asked<'_>]) -> Result<(), NotGranted> {
    let covers = || {
        asked
            .iter()
            .map(|mount| mount.dest)
            .filter(|d| is_system(d))
    };
    let nested = covers().find(|dest| covers().any(|o| o != *dest && dest.starts_with(o)));
    nested.map_or(Ok(()), |dest| Err(NotGranted::Reserved(dest.to_path_buf())))
}

/// Checks a mount over `dest`, in one of the system's folders. Whatever the
/// trampoline loads is out of reach, because it runs before the rules apply.
/// Hiding is fine: at worst the sandbox doesn't start.
fn check_system_cover(dest: &Path, hides: bool) -> Result<(), NotGranted> {
    let reserved = || NotGranted::Reserved(dest.to_path_buf());
    // The user can't write here, nor can the service, so it stays the same.
    let real = dest.canonicalize();
    let real = real.map_err(|_| NotGranted::Missing(dest.to_path_buf()))?;
    // A link would lead the mount somewhere else.
    let direct = |dir: &Path| {
        let below = dest.strip_prefix(dir).ok()?;
        Some(dir.canonicalize().ok()?.join(below))
    };
    let mut direct = system_dirs().filter_map(direct);
    if !direct.any(|direct| direct.components().eq(real.components())) {
        return Err(reserved());
    }
    if hides {
        return Ok(());
    }
    if system_dirs().any(|dir| dir == dest) {
        return Err(reserved());
    }
    let loader = LOADER_DIRS.iter().chain([&LOADER_CONFIG_DIR]);
    let loaded = loaded_libraries().map_err(|_| reserved())?;
    let loader = loader.map(PathBuf::from).chain(loaded);
    let near = |a: &Path, b: &Path| a.starts_with(b) || b.starts_with(a);
    for needed in loader {
        let needed_real = needed.canonicalize().unwrap_or_else(|_| needed.clone());
        for path in [dest, &real] {
            if near(path, &needed) || near(path, &needed_real) {
                return Err(reserved());
            }
        }
    }
    Ok(())
}

/// The libraries of this process, which is the same program as the
/// trampoline. Without the program itself: a sandbox has it in a folder of its
/// own, so the service can cover where it is out here.
pub(super) fn loaded_libraries() -> std::io::Result<Vec<PathBuf>> {
    /// What the kernel adds to the name of a file that was replaced since.
    const REPLACED: &str = " (deleted)";
    let maps = std::fs::read_to_string("/proc/self/maps")?;
    // Not `current_exe`, whose metadata is gone once the file is replaced.
    let own = std::fs::read_link("/proc/self/exe")?;
    let runs = |line: &&str| {
        let rights = line.split(' ').nth(1);
        rights.is_some_and(|rights| rights.contains('x'))
    };
    let mut files: Vec<PathBuf> = maps
        .lines()
        .filter(runs)
        .filter_map(|line| line.find('/').map(|at| &line[at..]))
        .filter(|path| Path::new(path) != own)
        .map(|path| PathBuf::from(path.strip_suffix(REPLACED).unwrap_or(path)))
        .collect();
    files.dedup();
    Ok(files)
}

/// Checks what isn't a path: that a program can get it at all.
fn check_texts(request: &SandboxRequest) -> Result<(), NotGranted> {
    let lists = [
        &request.read,
        &request.write,
        &request.execute,
        &request.sockets,
    ];
    let paths = lists.iter().map(|list| list.len()).sum::<usize>();
    if paths + request.mounts.len() > MAX_PATHS {
        return Err(NotGranted::TooMany);
    }
    if request.program.is_empty() || request.program.contains('\0') {
        return Err(NotGranted::BadText("program"));
    }
    if request.args.iter().any(|arg| arg.contains('\0')) {
        return Err(NotGranted::BadText("argument"));
    }
    let bad = |(name, value): (&String, &String)| {
        name.is_empty() || name.contains(['=', '\0']) || value.contains('\0')
    };
    if request.env.iter().any(bad) {
        return Err(NotGranted::BadText("environment variable"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
