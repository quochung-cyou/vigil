//! vigil_cloud: run, migrate and operate Vigil Cloud.
//!
//!   vigil_cloud serve   [--listen 127.0.0.1:8787] [--cors <origin>,...]   as VIGIL_DATABASE_URL (else DATABASE_URL)
//!   vigil_cloud migrate                                                   apply the schema (DATABASE_URL)
//!   vigil_cloud schema [--counts]                                         applied migrations and tables (no URL printed);
//!                                                                         --counts: every table's rows (read-only; complete as the owner)
//!   vigil_cloud app-role [--role vigil_app] [--out ~/.config/vigil/cloud-app.env]
//!                                                                         create the service's own role (bound by row-level security)
//!   vigil_cloud command-key [--out ~/.config/vigil/command-key.env] [--rotate] [--public-out KEYLIST]
//!                                                                         the staff-command signing key: written once (mode 600),
//!                                                                         only its public key and fingerprint printed, the key added
//!                                                                         to the room node image's KEYLIST (code/crates/vigil-nodes/keys/cloud-command-keys.pub)
//!   vigil_cloud places-audit [--env-file ~/.config/vigil/cloud.env]      read-only: counts of signed-off care places items B31c
//!                                                                         reads as no places (counts only; places_audit.rs)
//!   vigil_cloud purge                                                     delete care data past retention
//!   vigil_cloud factory --serial S --kind RoomNode|Robot|Gateway|Pendant --model M
//!                                                                         register a built device, print its label
//!   vigil_cloud export  --wing <wing_night.json.gz> [--layout <layout.json>] [--home <demo_home.json>] --out <dir> [--check]
//!                                                                         the Demo tenant for the static site
//!   vigil_cloud demo    --api <url> --wing <wing_night.json.gz> [--layout <layout.json>] [--home <demo_home.json>] [--speed X]
//!                                                                         onboard and play the Demo night against a running service
//!   vigil_cloud device-map-replies [--layout <layout.json>] --out <device_map_replies.json> [--check] [--scratch <dir>]
//!                                                                         every apartment's device map reply once the Demo is
//!                                                                         installed from the layout record alone (a private
//!                                                                         Postgres): the file the simulator commissions from;
//!                                                                         --check: compare byte for byte with a fresh generation
//!   (--home: the demo home's commissioned care values, code/crates/vigil-world/demo_home.json by default)
//!
//! DATABASE_URL may also come from ~/.config/vigil/cloud.env (a file of
//! KEY=value lines, mode 600), which is read when the variable is unset.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use vigil_cloud::api::{purge_expired, router};
use vigil_cloud::clock::{Clock, SystemClock};
use vigil_cloud::db::{connect, migrate};
use vigil_cloud::episodes::{CommandSigner, SIGNING_KEY_ENV};
use vigil_cloud::ids::Ids;
use vigil_cloud::AppState;
use vigil_contract::DeviceKind;

fn usage() -> ! {
    let doc = include_str!("vigil_cloud.rs");
    for line in doc.lines().take_while(|l| l.starts_with("//!")) {
        eprintln!("{}", line.trim_start_matches("//!").strip_prefix(' ').unwrap_or(""));
    }
    std::process::exit(2)
}

struct Args(Vec<String>);

impl Args {
    fn value(&self, flag: &str) -> Option<String> {
        self.0.iter().position(|a| a == flag).and_then(|i| self.0.get(i + 1).cloned())
    }
    fn has(&self, flag: &str) -> bool {
        self.0.iter().any(|a| a == flag)
    }
    fn need(&self, flag: &str) -> String {
        self.value(flag).unwrap_or_else(|| {
            eprintln!("missing {flag}");
            usage()
        })
    }
}

/// DATABASE_URL from the environment, else from ~/.config/vigil/cloud.env.
fn database_url() -> String {
    if let Ok(u) = std::env::var("DATABASE_URL") {
        return u;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let path = Path::new(&home).join(".config/vigil/cloud.env");
    if let Ok(text) = std::fs::read_to_string(&path) {
        for line in text.lines() {
            if let Some(v) = line.trim().strip_prefix("DATABASE_URL=") {
                return v.trim().trim_matches('"').to_string();
            }
        }
    }
    eprintln!("DATABASE_URL is not set (environment or {})", path.display());
    std::process::exit(2)
}

/// The service's connection: its own role (VIGIL_DATABASE_URL, see `app-role`)
/// when configured, else DATABASE_URL.
fn service_url() -> String {
    std::env::var("VIGIL_DATABASE_URL").ok().filter(|u| !u.is_empty()).unwrap_or_else(database_url)
}

/// places-audit's connection and where it came from (the key's name only): from
/// `--env-file` when given, else DATABASE_URL from the environment, else the
/// default env file. In a file, DATABASE_URL_UNPOOLED (the owner's direct
/// endpoint) comes before DATABASE_URL: through a transaction pooler the
/// session's read-only setting could stay on a server connection after the run.
fn audit_url(args: &Args) -> (String, String) {
    let file = if args.has("--env-file") {
        PathBuf::from(args.need("--env-file"))
    } else if let Ok(u) = std::env::var("DATABASE_URL") {
        return ("DATABASE_URL from the environment".into(), u);
    } else {
        Path::new(&std::env::var("HOME").unwrap_or_default()).join(".config/vigil/cloud.env")
    };
    for key in ["DATABASE_URL_UNPOOLED", "DATABASE_URL"] {
        if let Some(u) = env_file_value(&file, key).filter(|u| !u.is_empty()) {
            return (format!("{key} from the env file"), u);
        }
    }
    die(format!("neither DATABASE_URL_UNPOOLED nor DATABASE_URL is in {}", file.display()))
}

/// The value of `key` in an env file of KEY=value lines.
fn env_file_value(path: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().find_map(|l| l.trim().strip_prefix(&format!("{key}=")).map(|v| v.trim().trim_matches('"').to_string()))
}

/// `url` with its user and password replaced (postgres://user:pass@host/db?…).
fn with_credentials(url: &str, user: &str, password: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let (_, host) = rest.split_once('@')?;
    Some(format!("{scheme}://{user}:{password}@{host}"))
}

/// Set KEY=value in an env file (created mode 600), replacing an earlier KEY line.
fn write_env_value(path: &Path, key: &str, value: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = old.lines().filter(|l| !l.trim().starts_with(&format!("{key}="))).map(str::to_string).collect();
    lines.push(format!("{key}={value}"));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.write_all((lines.join("\n") + "\n").as_bytes())?;
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))
}

fn die(e: impl std::fmt::Display) -> ! {
    eprintln!("vigil_cloud: {e}");
    std::process::exit(1)
}

#[tokio::main]
async fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = argv.first().cloned() else { usage() };
    let args = Args(argv[1..].to_vec());
    match cmd.as_str() {
        "serve" => {
            if let Ok(owner) = std::env::var("DATABASE_URL") {
                // Migrations as the schema owner, when given; the service itself runs as its own role.
                let pool = connect(&owner).await.unwrap_or_else(|e| die(e));
                migrate(&pool).await.unwrap_or_else(|e| die(e));
            }
            let pool = connect(&service_url()).await.unwrap_or_else(|e| die(e));
            if !vigil_cloud::db::bound_by_rls(&pool).await.unwrap_or_else(|e| die(e)) {
                die("the database role bypasses row-level security; run `vigil_cloud app-role` and use VIGIL_DATABASE_URL");
            }
            let listen = args.value("--listen").unwrap_or_else(|| "127.0.0.1:8787".into());
            let cors: Vec<String> = args.value("--cors").map(|c| c.split(',').map(str::to_string).collect()).unwrap_or_default();
            let mut state = AppState::new(pool, Arc::new(SystemClock), Ids::Random);
            match CommandSigner::from_env().unwrap_or_else(|e| die(e)) {
                Some(signer) => {
                    eprintln!("vigil_cloud: staff commands signed with public key {}", signer.public_key_b64());
                    state = state.with_signer(signer);
                }
                None => eprintln!("vigil_cloud: {SIGNING_KEY_ENV} is not set: staff actions answer 503"),
            }
            let app = router(state, &cors);
            let listener = tokio::net::TcpListener::bind(&listen).await.unwrap_or_else(|e| die(e));
            eprintln!("vigil_cloud: serving on http://{listen}");
            axum::serve(listener, app).await.unwrap_or_else(|e| die(e));
        }
        "migrate" => {
            let pool = connect(&database_url()).await.unwrap_or_else(|e| die(e));
            migrate(&pool).await.unwrap_or_else(|e| die(e));
            eprintln!("vigil_cloud: schema up to date");
        }
        "app-role" => {
            // As the schema owner (DATABASE_URL): create or rotate the service's role, write its URL.
            let role = args.value("--role").unwrap_or_else(|| "vigil_app".into());
            let home = std::env::var("HOME").unwrap_or_default();
            let env_file = args.value("--env-file").map(PathBuf::from).unwrap_or_else(|| Path::new(&home).join(".config/vigil/cloud.env"));
            let template_key = args.value("--template-key").unwrap_or_else(|| "DATABASE_URL".into());
            let out = args.value("--out").map(PathBuf::from).unwrap_or_else(|| Path::new(&home).join(".config/vigil/cloud-app.env"));
            let template = env_file_value(&env_file, &template_key)
                .unwrap_or_else(|| die(format!("{template_key} is not in {}", env_file.display())));
            let pool = connect(&database_url()).await.unwrap_or_else(|e| die(e));
            let password = vigil_cloud::ids::secret_token();
            vigil_cloud::db::provision_app_role(&pool, &role, &password).await.unwrap_or_else(|e| die(e));
            let url = with_credentials(&template, &role, &password).unwrap_or_else(|| die("cannot read the template URL"));
            // Check the new role before writing it down.
            let app = connect(&url).await.unwrap_or_else(|e| die(format!("connecting as {role}: {e}")));
            let bound = vigil_cloud::db::bound_by_rls(&app).await.unwrap_or_else(|e| die(e));
            if !bound {
                die(format!("{role} still bypasses row-level security"));
            }
            write_env_value(&out, "VIGIL_DATABASE_URL", &url).unwrap_or_else(|e| die(e));
            println!("role {role}: login, bound by row-level security; VIGIL_DATABASE_URL written to {} (mode 600, not printed)", out.display());
        }
        "schema" => {
            // What is applied where DATABASE_URL points: migration versions and the tables (no URL printed).
            let pool = connect(&database_url()).await.unwrap_or_else(|e| die(e));
            let rows: Vec<(i64, String, bool)> =
                sqlx::query_as("select version, description, success from _sqlx_migrations order by version")
                    .fetch_all(&pool)
                    .await
                    .unwrap_or_else(|e| die(e));
            for (v, d, ok) in &rows {
                println!("migration {v} {d}{}", if *ok { "" } else { " (FAILED)" });
            }
            let tables: Vec<String> = sqlx::query_scalar(
                "select table_name::text from information_schema.tables where table_schema = 'public' and table_type = 'BASE TABLE' order by 1",
            )
            .fetch_all(&pool)
            .await
            .unwrap_or_else(|e| die(e));
            println!("tables ({}): {}", tables.len(), tables.join(", "));
            let rls: i64 = sqlx::query_scalar("select count(*) from pg_class c join pg_namespace n on n.oid = c.relnamespace where n.nspname = 'public' and c.relrowsecurity and c.relforcerowsecurity")
                .fetch_one(&pool)
                .await
                .unwrap_or_else(|e| die(e));
            println!("tables under forced row-level security: {rls}");
            // Row-level security binds only roles that are neither superusers nor BYPASSRLS.
            let (sup, bypass): (bool, bool) =
                sqlx::query_as("select rolsuper, rolbypassrls from pg_roles where rolname = current_user")
                    .fetch_one(&pool)
                    .await
                    .unwrap_or_else(|e| die(e));
            println!("service role bound by row-level security: {}", if sup || bypass { "NO (superuser or BYPASSRLS)" } else { "yes" });
            if args.has("--counts") {
                // The owner's read-only audit before a migration that drops data: every
                // table's rows. Complete only for a role that row-level security does not filter.
                println!("row counts ({}):", if sup || bypass { "complete: this role sees every tenant" } else { "PARTIAL: row-level security filters this role" });
                for t in &tables {
                    let n: i64 = sqlx::query_scalar(&format!("select count(*) from public.\"{}\"", t.replace('"', "\"\"")))
                        .fetch_one(&pool)
                        .await
                        .unwrap_or_else(|e| die(e));
                    println!("  {t}: {n}");
                }
            } else if sup || bypass {
                std::process::exit(3);
            }
        }
        "command-key" => {
            // The seed stays in its mode-600 file; only the public key is printed.
            let home = std::env::var("HOME").unwrap_or_default();
            let out = args.value("--out").map(PathBuf::from).unwrap_or_else(|| Path::new(&home).join(".config/vigil/command-key.env"));
            let signer = match env_file_value(&out, SIGNING_KEY_ENV) {
                Some(seed) if !args.has("--rotate") => {
                    let s = CommandSigner::from_seed_b64(&seed).unwrap_or_else(|e| die(format!("{}: {e}", out.display())));
                    println!("{SIGNING_KEY_ENV} already in {} (kept; --rotate replaces it)", out.display());
                    s
                }
                _ => {
                    let (s, seed) = CommandSigner::generate();
                    write_env_value(&out, SIGNING_KEY_ENV, &seed).unwrap_or_else(|e| die(e));
                    println!("{SIGNING_KEY_ENV} written to {} (mode 600, not printed)", out.display());
                    s
                }
            };
            println!("public key (base64url): {}", signer.public_key_b64());
            println!("public key fingerprint (sha256): {}", signer.fingerprint());
            // The room node image's list of accepted keys (not secret: committed with its
            // sources, code/crates/vigil-nodes/keys/cloud-command-keys.pub): appended, never rewritten.
            if let Some(path) = args.value("--public-out").map(PathBuf::from) {
                let list = std::fs::read_to_string(&path).unwrap_or_default();
                let note = if args.has("--rotate") { "rotation" } else { "initial" };
                let date = SystemClock.now().format("%Y-%m-%d").to_string();
                match vigil_cloud::episodes::add_to_key_list(&list, &signer.public_key_b64(), &date, note) {
                    Some(text) => {
                        std::fs::write(&path, text).unwrap_or_else(|e| die(e));
                        println!("public key added to {} ({note})", path.display());
                    }
                    None => println!("public key already listed in {}", path.display()),
                }
            }
        }
        "places-audit" => {
            // Read-only, counts only (places_audit.rs): never migrates, prints no value, id or URL.
            let (source, url) = audit_url(&args);
            let mut conn = vigil_cloud::places_audit::session(&url).await.unwrap_or_else(|e| die(e));
            let audit = vigil_cloud::places_audit::audit(&mut conn).await.unwrap_or_else(|e| die(e));
            sqlx::Connection::close(conn).await.unwrap_or_else(|e| die(vigil_cloud::places_audit::printable(&e)));
            println!("places-audit: one read-only transaction, rolled back, as a role that sees every tenant ({source})");
            print!("{audit}");
        }
        "purge" => {
            let pool = connect(&database_url()).await.unwrap_or_else(|e| die(e));
            let n = purge_expired(&pool, SystemClock.now()).await.unwrap_or_else(|e| die(e));
            eprintln!("vigil_cloud: deleted {n} rows past retention");
        }
        "factory" => {
            let pool = connect(&database_url()).await.unwrap_or_else(|e| die(e));
            let kind = match args.need("--kind").as_str() {
                "RoomNode" => DeviceKind::RoomNode,
                "Robot" => DeviceKind::Robot,
                "Gateway" => DeviceKind::Gateway,
                "Pendant" => DeviceKind::Pendant,
                _ => usage(),
            };
            let d = vigil_cloud::factory::register(&pool, &args.need("--serial"), kind, &args.need("--model"), SystemClock.now())
                .await
                .unwrap_or_else(|e| die(e));
            // The label and the device's secure storage; the cloud keeps only digests.
            println!("serial         {}", d.serial);
            println!("claim code     {}", d.claim_code);
            let origin = std::env::var(vigil_cloud::factory::SITE_ORIGIN_ENV).unwrap_or_else(|_| vigil_cloud::factory::DEFAULT_SITE_ORIGIN.into());
            println!("label QR       {}", d.qr_payload(&origin));
            println!("factory secret {}  (write to the device's secure storage; shown once)", d.factory_secret);
        }
        "export" => {
            let wing = PathBuf::from(args.need("--wing"));
            let out = PathBuf::from(args.need("--out"));
            let scratch = args.value("--scratch").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("vigil-cloud-export"));
            let label = args.value("--wing-label").unwrap_or_else(|| "web/public/recordings/wing_night.json.gz".into());
            let layout = PathBuf::from(args.value("--layout").unwrap_or_else(|| format!("../{}", vigil_cloud::demo::LAYOUT_RECORD)));
            let layout_label = args.value("--layout-label").unwrap_or_else(|| vigil_cloud::demo::LAYOUT_RECORD.into());
            let home = PathBuf::from(args.value("--home").unwrap_or_else(|| format!("../{}", vigil_cloud::demo::HOME_RECORD)));
            let home_label = args.value("--home-label").unwrap_or_else(|| vigil_cloud::demo::HOME_RECORD.into());
            let exp = vigil_cloud::export::export(&wing, &label, &layout, &layout_label, &home, &home_label, &scratch)
                .await
                .unwrap_or_else(|e| die(e));
            if args.has("--check") {
                let diffs = vigil_cloud::export::compare(&out, &exp);
                if diffs.is_empty() {
                    eprintln!("check: OK ({} files identical to a fresh export)", exp.files.len());
                } else {
                    for d in &diffs {
                        eprintln!("  {d}");
                    }
                    die(format!("{} of {} files differ from a fresh export; run without --check", diffs.len(), exp.files.len()));
                }
            } else {
                let stale = vigil_cloud::export::write(&out, &exp).unwrap_or_else(|e| die(e));
                eprintln!(
                    "vigil_cloud: wrote {} files to {} ({} uplinks in {} batches, {} staff actions)",
                    exp.files.len(),
                    out.display(),
                    exp.stats.uplinks,
                    exp.stats.batches,
                    exp.stats.staff_actions
                );
                for s in stale {
                    eprintln!("  not part of this export (left in place): {}", s.display());
                }
            }
        }
        "device-map-replies" => {
            let out = PathBuf::from(args.need("--out"));
            let scratch = args.value("--scratch").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("vigil-cloud-replies"));
            let layout = PathBuf::from(args.value("--layout").unwrap_or_else(|| format!("../{}", vigil_cloud::demo::LAYOUT_RECORD)));
            let replies = vigil_cloud::replies::generate(&layout, &scratch).await.unwrap_or_else(|e| die(e));
            let bytes = vigil_cloud::replies::to_bytes(&replies);
            if args.has("--check") {
                match vigil_cloud::replies::check(&out, &bytes) {
                    None => eprintln!("check: OK ({} replies, {} bytes, identical to a fresh generation)", replies.len(), bytes.len()),
                    Some(why) => die(format!("{why}; run without --check")),
                }
            } else {
                std::fs::write(&out, &bytes).unwrap_or_else(|e| die(format!("{}: {e}", out.display())));
                eprintln!("vigil_cloud: wrote {} replies ({} bytes) to {}", replies.len(), bytes.len(), out.display());
            }
        }
        "demo" => {
            let api = vigil_cloud::transport::Transport::http(&args.need("--api"));
            let wing_path = PathBuf::from(args.need("--wing"));
            let (_, wing) = vigil_cloud::demo::read_wing(&wing_path).unwrap_or_else(|e| die(e));
            let speed: f64 = args.value("--speed").map(|s| s.parse().unwrap_or_else(|_| usage())).unwrap_or(1.0);
            let pool = connect(&database_url()).await.unwrap_or_else(|e| die(e));
            let layout = PathBuf::from(args.value("--layout").unwrap_or_else(|| format!("../{}", vigil_cloud::demo::LAYOUT_RECORD)));
            let (_, record) = vigil_cloud::demo::read_layout(&layout).unwrap_or_else(|e| die(e));
            let home = PathBuf::from(args.value("--home").unwrap_or_else(|| format!("../{}", vigil_cloud::demo::HOME_RECORD)));
            let (_, home) = vigil_cloud::demo::read_home(&home).unwrap_or_else(|e| die(e));
            let demo = vigil_cloud::demo::seed(&api, &pool, None, &wing, &record, &home).await.unwrap_or_else(|e| die(e));
            eprintln!("vigil_cloud: Demo tenant onboarded; playing the night at {speed}x");
            let stats = vigil_cloud::demo::replay(&api, &wing, &demo, vigil_cloud::demo::Pace::RealTime { speed })
                .await
                .unwrap_or_else(|e| die(e));
            eprintln!("vigil_cloud: {stats:?}");
        }
        _ => usage(),
    }
}
