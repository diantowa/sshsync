use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use sshsync_core::location::{self, Location, Source};
use sshsync_core::topology::{Forward, Host, Net, NetKind, Reach, Topology};
use sshsync_core::{key, paths};

#[derive(Parser)]
#[command(
    name = "sshsync",
    version,
    about = "Sync & manage SSH keys across Windows, WSL and other devices"
)]
struct Cli {
    /// .ssh directory to use (default: ~/.ssh, or $SSHSYNC_SSH_DIR)
    #[arg(long, global = true)]
    dir: Option<PathBuf>,

    /// Override location: network id, `outside`, or `auto` (default: detect from IP)
    #[arg(long, global = true, env = "SSHSYNC_AT")]
    at: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Security check: keys spread too widely, pubkeys not installed yet
    Audit,
    /// Show which network this device is on (detected from IP)
    Where,
    /// Manage SSH keys
    #[command(subcommand)]
    Key(KeyCmd),
    /// Manage hosts and jump routes
    #[command(subcommand)]
    Host(HostCmd),
    /// Manage networks (LAN, tailnet, ...)
    #[command(subcommand)]
    Net(NetCmd),
    /// Write ~/.ssh/config.d/sshsync.conf from the topology
    Apply {
        /// Only print the result, write nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Check GitHub for a newer release and update this binary
    Update {
        /// Only report whether an update is available
        #[arg(long)]
        check: bool,
    },
}

#[derive(Subcommand)]
enum HostCmd {
    /// List all hosts with their route from the current location
    #[command(alias = "ls")]
    List,
    /// Add a new host
    Add {
        alias: String,
        hostname: String,
        #[command(flatten)]
        opts: HostOpts,
    },
    /// Change an existing host
    Set {
        alias: String,
        #[arg(long)]
        hostname: Option<String>,
        #[command(flatten)]
        opts: HostOpts,
        /// Remove the jump: connect directly
        #[arg(long, conflicts_with = "jump")]
        direct: bool,
        /// Remove all port forwards
        #[arg(long)]
        clear_forwards: bool,
    },
    /// Remove a host
    #[command(alias = "remove")]
    Rm { alias: String },
}

#[derive(Args)]
struct HostOpts {
    #[arg(short, long)]
    user: Option<String>,
    #[arg(short, long)]
    port: Option<u16>,
    /// Key name in ~/.ssh
    #[arg(short, long)]
    key: Option<String>,
    /// Go through this host (ProxyJump)
    #[arg(short = 'J', long)]
    jump: Option<String>,
    /// Network the host is in
    #[arg(long)]
    net: Option<String>,
    /// Reachable from outside its network (e.g. a bastion with a public IP)
    #[arg(long, num_args = 0..=1, default_missing_value = "true")]
    exposed: Option<bool>,
    /// Port forward, ssh -L format: 3389:localhost:3389 (repeatable)
    #[arg(short = 'L', long = "forward")]
    forward: Vec<Forward>,
}

impl HostOpts {
    fn apply_to(self, h: &mut Host) {
        if self.user.is_some() {
            h.user = self.user;
        }
        if self.port.is_some() {
            h.port = self.port;
        }
        if self.key.is_some() {
            h.key = self.key;
        }
        if self.jump.is_some() {
            h.jump = self.jump;
        }
        if self.net.is_some() {
            h.net = self.net;
        }
        if let Some(e) = self.exposed {
            h.exposed = e;
        }
        h.forward.extend(self.forward);
    }
}

#[derive(Subcommand)]
enum NetCmd {
    /// List all networks
    #[command(alias = "ls")]
    List,
    /// Add or change a network
    Add {
        id: String,
        /// lan | tailscale | public
        #[arg(long, default_value = "lan")]
        kind: NetKind,
        #[arg(long)]
        cidr: Option<String>,
        #[arg(long)]
        label: Option<String>,
    },
    /// Remove a network (move its hosts out first)
    #[command(alias = "remove")]
    Rm { id: String },
}

#[derive(Subcommand)]
enum KeyCmd {
    /// List all keys
    #[command(alias = "ls")]
    List,
    /// Generate a new ed25519 key
    New {
        name: String,
        /// Key comment (default: user@hostname)
        #[arg(short = 'C', long)]
        comment: Option<String>,
        /// Don't ask for a passphrase
        #[arg(long)]
        no_passphrase: bool,
    },
    /// Remove a key (moved to .sshsync-trash, not deleted permanently)
    #[command(alias = "remove")]
    Rm {
        name: String,
        /// Don't ask for confirmation
        #[arg(short, long)]
        yes: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Command::Update { check } = cli.command {
        return update(check);
    }
    let dir = match cli.dir {
        Some(d) => d,
        None => paths::ssh_dir()?,
    };

    match cli.command {
        Command::Key(KeyCmd::List) => list(&dir),
        Command::Key(KeyCmd::New {
            name,
            comment,
            no_passphrase,
        }) => new(&dir, &name, comment, no_passphrase),
        Command::Key(KeyCmd::Rm { name, yes }) => rm(&dir, &name, yes),
        Command::Host(cmd) => host(&dir, cli.at.as_deref(), cmd),
        Command::Where => where_(&dir, cli.at.as_deref()),
        Command::Audit => audit(&dir),
        Command::Net(cmd) => net(&dir, cmd),
        Command::Apply { dry_run } => apply(&dir, cli.at.as_deref(), dry_run),
        Command::Update { .. } => unreachable!("handled above"),
    }
}

fn update(check_only: bool) -> Result<()> {
    use sshsync_core::update;
    let current = update::current();
    println!("Checking {} for updates...", update::repo());
    let Some(rel) = update::check()? else {
        println!("sshsync {current} is up to date.");
        return Ok(());
    };
    println!("sshsync {} is available (you have {current}).", rel.version);
    println!("Release notes: {}", rel.page);
    if check_only {
        println!("Run `sshsync update` to install it.");
        return Ok(());
    }
    let Some(asset) = rel.cli_asset() else {
        bail!(
            "this release has no build for {}; download it from {}",
            update::target(),
            rel.page
        );
    };
    let exe = std::env::current_exe().context("cannot locate the running binary")?;
    let dir = exe.parent().context("the running binary has no folder")?;
    let tmp = dir.join(format!(".{}.download", asset.name));
    let mut last = 0;
    update::download(asset, &tmp, |done, total| {
        let pct = done * 100 / total.max(1);
        if pct >= last + 10 || done == total {
            last = pct;
            eprint!("\rDownloading {} ... {pct:>3}%", asset.name);
        }
    })
    .inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    eprintln!();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("cannot make {} executable", tmp.display()))?;
    }
    let swapped = self_replace::self_replace(&tmp);
    let _ = std::fs::remove_file(&tmp);
    swapped.with_context(|| format!("cannot replace {}", exe.display()))?;
    println!("Updated to sshsync {}.", rel.version);
    Ok(())
}

fn load(dir: &Path) -> Result<(PathBuf, Topology)> {
    let path = paths::topology_file(dir);
    let t = Topology::load(&path)?;
    Ok((path, t))
}

/// Effective location: `--at` if given, otherwise detected from local IPs.
fn locate(t: &Topology, manual: Option<&str>) -> Location {
    location::resolve(t, manual, &location::local_ips())
}

fn describe(l: &Location) -> String {
    let net = l.at().unwrap_or("unknown");
    match &l.source {
        Source::Manual => format!("{net} (manual)"),
        Source::Detected(ip) => format!("{net} (detected from {ip})"),
        Source::NoMatch => format!("{net} (IP matches no network)"),
        Source::Unknown => "unknown (no LAN network with --cidr yet)".into(),
    }
}

fn audit(dir: &Path) -> Result<()> {
    let (_, t) = load(dir)?;
    let errs = t.validate();
    let warns = t.audit();
    for i in &errs {
        println!("✗ {i}");
    }
    for i in &warns {
        println!("⚠ {i}");
    }
    if errs.is_empty() && warns.is_empty() {
        println!("✓ No issues");
    }
    if !errs.is_empty() {
        bail!("{} error", errs.len());
    }
    Ok(())
}

fn where_(dir: &Path, manual: Option<&str>) -> Result<()> {
    let (_, t) = load(dir)?;
    let l = locate(&t, manual);
    println!("Location: {}", describe(&l));
    if matches!(l.source, Source::NoMatch | Source::Unknown) {
        let ips: Vec<String> = location::local_ips()
            .iter()
            .map(ToString::to_string)
            .collect();
        println!("This device's IPs: {}", ips.join(", "));
    }
    Ok(())
}

fn host(dir: &Path, manual: Option<&str>, cmd: HostCmd) -> Result<()> {
    let (path, mut t) = load(dir)?;
    let loc = locate(&t, manual);
    let at = loc.at();
    match cmd {
        HostCmd::List => {
            if t.hosts.is_empty() {
                println!("No hosts yet. Add one with: sshsync host add <alias> <hostname>");
                return Ok(());
            }
            let w = t.hosts.keys().map(String::len).max().unwrap_or(5).max(5);
            let hw = t
                .hosts
                .values()
                .map(|h| h.hostname.len())
                .max()
                .unwrap_or(8)
                .max(8);
            println!(
                "{:w$}  {:hw$}  {:8}  {:5}  {:10}  RUTE",
                "ALIAS", "HOSTNAME", "USER", "PORT", "KEY"
            );
            for (alias, h) in &t.hosts {
                let route = match t.route(alias, at) {
                    Ok(r) if r.len() == 1 => "direct".to_string(),
                    Ok(r) => r.join(" → "),
                    Err(why) => format!("✗ {why}"),
                };
                println!(
                    "{alias:w$}  {:hw$}  {:8}  {:5}  {:10}  {route}",
                    h.hostname,
                    h.user.as_deref().unwrap_or("-"),
                    h.port.map_or("-".into(), |p| p.to_string()),
                    h.key.as_deref().unwrap_or("-"),
                );
            }
            println!("\nLokasi: {}", describe(&loc));
            return Ok(());
        }
        HostCmd::Add {
            alias,
            hostname,
            opts,
        } => {
            if t.hosts.contains_key(&alias) {
                bail!("host {alias:?} already exists, use `sshsync host set`");
            }
            let mut h = Host {
                hostname,
                ..Host::default()
            };
            opts.apply_to(&mut h);
            t.hosts.insert(alias.clone(), h);
            t.save(&path)?;
            println!("✓ Host {alias} ditambahkan");
        }
        HostCmd::Set {
            alias,
            hostname,
            opts,
            direct,
            clear_forwards,
        } => {
            let h = t
                .hosts
                .get_mut(&alias)
                .with_context(|| format!("host {alias:?} not found"))?;
            if let Some(hn) = hostname {
                h.hostname = hn;
            }
            if direct {
                h.jump = None;
            }
            if clear_forwards {
                h.forward.clear();
            }
            opts.apply_to(h);
            t.save(&path)?;
            println!("✓ Host {alias} diubah");
        }
        HostCmd::Rm { alias } => {
            let deps = t.dependents(&alias);
            if !deps.is_empty() {
                bail!("{alias} is still used as a jump by: {}", deps.join(", "));
            }
            if t.hosts.remove(&alias).is_none() {
                bail!("host {alias:?} not found");
            }
            t.save(&path)?;
            println!("✓ Host {alias} dihapus");
        }
    }
    println!("  Run `sshsync apply` to update your ssh config.");
    Ok(())
}

fn net(dir: &Path, cmd: NetCmd) -> Result<()> {
    let (path, mut t) = load(dir)?;
    match cmd {
        NetCmd::List => {
            if t.nets.is_empty() {
                println!(
                    "No networks yet. Add one with: sshsync net add home --cidr 192.168.1.0/24"
                );
            }
            for (id, n) in &t.nets {
                let count = t
                    .hosts
                    .values()
                    .filter(|h| h.net.as_deref() == Some(id))
                    .count();
                println!(
                    "{id:12}  {:9}  {:18}  {count} host",
                    n.kind.to_string(),
                    n.cidr.as_deref().unwrap_or("-")
                );
            }
        }
        NetCmd::Add {
            id,
            kind,
            cidr,
            label,
        } => {
            let n = t.nets.entry(id.clone()).or_insert_with(Net::default);
            n.kind = kind;
            if cidr.is_some() {
                n.cidr = cidr;
            }
            if label.is_some() {
                n.label = label;
            }
            t.save(&path)?;
            println!("✓ Network {id} saved");
        }
        NetCmd::Rm { id } => {
            let used: Vec<&str> = t
                .hosts
                .iter()
                .filter(|(_, h)| h.net.as_deref() == Some(&id))
                .map(|(a, _)| a.as_str())
                .collect();
            if !used.is_empty() {
                bail!("network {id} still contains: {}", used.join(", "));
            }
            if t.nets.remove(&id).is_none() {
                bail!("network {id:?} not found");
            }
            t.save(&path)?;
            println!("✓ Network {id} dihapus");
        }
    }
    Ok(())
}

fn apply(dir: &Path, manual: Option<&str>, dry_run: bool) -> Result<()> {
    let (_, t) = load(dir)?;
    let loc = locate(&t, manual);
    let at = loc.at();
    if dry_run {
        t.check()?;
        print!("{}", t.render(at));
        return Ok(());
    }
    let a = t.apply(dir, at)?;
    println!("✓ Wrote {} · location {}", a.conf.display(), describe(&loc));
    if a.include_added {
        println!(
            "✓ Added `Include config.d/*.conf` to {}",
            dir.join("config").display()
        );
        println!("  (backup: {})", dir.join("config.sshsync-bak").display());
    }
    for s in &a.skipped {
        if let Reach::Unreachable(why) = t.reach(s, at) {
            println!("⚠ {s} skipped: {why}");
        }
    }
    if loc.source == Source::Unknown {
        println!(
            "  Tip: set a network CIDR (sshsync net add <id> --cidr 192.168.1.0/24) so your location is detected automatically"
        );
    }
    Ok(())
}

fn list(dir: &Path) -> Result<()> {
    let keys = key::list(dir)?;
    if keys.is_empty() {
        println!("No keys in {} yet", dir.display());
        return Ok(());
    }
    let w = keys.iter().map(|k| k.name.len()).max().unwrap_or(4).max(4);
    println!(
        "{:w$}  {:11}  {:4}  {:10}  FINGERPRINT / COMMENT",
        "NAME", "TYPE", "PASS", "FILES"
    );
    for k in &keys {
        let pass = match k.encrypted {
            Some(true) => "yes",
            Some(false) => "no",
            None => "-",
        };
        let files = match (k.has_private, k.has_public) {
            (true, true) => "priv+pub",
            (true, false) => "priv",
            (false, true) => "pub",
            (false, false) => "-",
        };
        println!(
            "{:w$}  {:11}  {:4}  {:10}  {}  {}",
            k.name, k.algorithm, pass, files, k.fingerprint, k.comment
        );
        if let Some(warn) = &k.warning {
            println!("{:w$}  ⚠ {warn}", "");
        }
    }
    Ok(())
}

fn new(dir: &Path, name: &str, comment: Option<String>, no_passphrase: bool) -> Result<()> {
    key::validate_name(name)?;
    let comment = comment.unwrap_or_else(paths::default_comment);
    let passphrase = if no_passphrase {
        None
    } else {
        let p1 = rpassword::prompt_password("Passphrase (leave empty for none): ")?;
        if !p1.is_empty() {
            let p2 = rpassword::prompt_password("Repeat passphrase: ")?;
            if p1 != p2 {
                bail!("passphrases do not match");
            }
        }
        Some(p1)
    };

    let info = key::generate(
        dir,
        &key::NewKey {
            name,
            comment: &comment,
            passphrase: passphrase.as_deref(),
        },
    )
    .with_context(|| format!("failed to create key {name:?}"))?;
    println!("✓ Key created: {}", dir.join(&info.name).display());
    println!(
        "  {}  {}  {}",
        info.algorithm, info.fingerprint, info.comment
    );
    if info.encrypted == Some(false) {
        println!("  ⚠ no passphrase");
    }
    Ok(())
}

fn rm(dir: &Path, name: &str, yes: bool) -> Result<()> {
    if !yes {
        print!("Remove key {name:?} from {}? [y/N] ", dir.display());
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            println!("Batal.");
            return Ok(());
        }
    }
    let dest = key::remove(dir, name)?;
    println!("✓ Moved to {}", dest.display());
    Ok(())
}
