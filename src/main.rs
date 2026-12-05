use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::{collections::HashMap, error::Error, fs, thread, time::Duration};

type Res<T> = Result<T, Box<dyn Error>>;

#[derive(Deserialize)]
struct Config {
    immich_url: String,
    #[serde(default = "default_interval")]
    interval: u64, // seconds between runs; 0 = run once and exit
    job: Vec<Job>,
}
fn default_interval() -> u64 {
    3600
}

#[derive(Deserialize)]
struct Job {
    api_key: String,
    people: Vec<String>, // person names or ids
    #[serde(default, rename = "match")]
    mode: Mode,
    album: String,
    #[serde(default)]
    prune: bool,
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Any, // photos with at least one of the people
    All, // photos with all of the people together
}

/// A person or an album: both are looked up by name.
#[derive(Deserialize)]
struct Named {
    id: String,
    #[serde(alias = "albumName")]
    name: String,
}
#[derive(Deserialize)]
struct People {
    people: Vec<Named>,
    #[serde(rename = "hasNextPage", default)]
    has_next_page: bool,
}
#[derive(Deserialize)]
struct Id {
    id: String,
}
#[derive(Deserialize)]
struct Asset {
    id: String,
    #[serde(rename = "ownerId")]
    owner_id: String,
}
#[derive(Deserialize)]
struct SearchPage {
    items: Vec<Asset>,
    #[serde(rename = "nextPage")]
    next_page: Option<String>,
}
#[derive(Deserialize)]
struct Search {
    assets: SearchPage,
}

struct Api<'a> {
    agent: &'a ureq::Agent,
    base: &'a str,
    key: &'a str,
}

impl Api<'_> {
    fn req(&self, method: &str, path: &str) -> ureq::Request {
        self.agent.request(method, &format!("{}/api{path}", self.base)).set("x-api-key", self.key)
    }
    fn get<T: DeserializeOwned>(&self, path: &str) -> Res<T> {
        Ok(self.req("GET", path).call()?.into_json()?)
    }
    fn send<T: DeserializeOwned>(&self, method: &str, path: &str, body: Value) -> Res<T> {
        Ok(self.req(method, path).send_json(body)?.into_json()?)
    }

    fn people(&self) -> Res<Vec<Named>> {
        let mut out = vec![];
        for page in 1.. {
            let p: People = self.get(&format!("/people?withHidden=true&size=1000&page={page}"))?;
            out.extend(p.people);
            if !p.has_next_page {
                break;
            }
        }
        Ok(out)
    }

    /// Asset id -> owner id for a metadata search filter (Immich ANDs personIds).
    fn search(&self, filter: Value, out: &mut HashMap<String, String>) -> Res<()> {
        for page in 1.. {
            let mut body = filter.clone();
            body["page"] = json!(page);
            body["size"] = json!(1000);
            let s: Search = self.send("POST", "/search/metadata", body)?;
            out.extend(s.assets.items.into_iter().map(|a| (a.id, a.owner_id)));
            if s.assets.next_page.is_none() {
                break;
            }
        }
        Ok(())
    }

    /// Owned or shared album with this name, created if missing.
    fn album(&self, name: &str) -> Res<String> {
        if let Some(id) = find(&self.get::<Vec<Named>>("/albums")?, name)? {
            return Ok(id);
        }
        println!("creating album '{name}'");
        Ok(self.send::<Id>("POST", "/albums", json!({"albumName": name}))?.id)
    }

    fn change(&self, method: &str, album: &str, ids: &[&String]) -> Res<()> {
        for chunk in ids.chunks(1000) {
            self.send::<Value>(method, &format!("/albums/{album}/assets"), json!({"ids": chunk}))?;
        }
        Ok(())
    }
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// Id of the single item with this name (case-insensitive); error if several match.
fn find(items: &[Named], name: &str) -> Res<Option<String>> {
    let hits: Vec<_> = items.iter().filter(|p| p.name.eq_ignore_ascii_case(name)).collect();
    match hits[..] {
        [p] => Ok(Some(p.id.clone())),
        [] => Ok(None),
        _ => Err(format!("several named '{name}', use the id").into()),
    }
}

fn resolve(people: &[Named], wanted: &[String]) -> Res<Vec<String>> {
    wanted
        .iter()
        .map(|w| match is_uuid(w) {
            true => Ok(w.clone()),
            false => find(people, w)?.ok_or_else(|| format!("no person named '{w}'").into()),
        })
        .collect()
}

/// Album assets to remove: no longer matching AND owned by this job's user. Immich's album search
/// returns every member's photos in a shared album, so without the owner check one user's job
/// would remove another user's photos.
fn to_remove<'a>(have: &'a HashMap<String, String>, want: &HashMap<String, String>, me: &str) -> Vec<&'a String> {
    have.iter().filter(|(id, owner)| *owner == me && !want.contains_key(*id)).map(|(id, _)| id).collect()
}

fn run_job(agent: &ureq::Agent, base: &str, job: &Job) -> Res<()> {
    let api = Api { agent, base, key: &job.api_key };
    let ids = resolve(&api.people()?, &job.people)?;
    let mut want = HashMap::new();
    match job.mode {
        Mode::All => api.search(json!({"personIds": ids}), &mut want)?,
        Mode::Any => {
            for id in &ids {
                api.search(json!({"personIds": [id]}), &mut want)?
            }
        }
    }
    let album = api.album(&job.album)?;
    let mut have = HashMap::new();
    api.search(json!({"albumIds": [album]}), &mut have)?;

    let add: Vec<_> = want.keys().filter(|id| !have.contains_key(*id)).collect();
    api.change("PUT", &album, &add)?;
    // Only reached when every API call above succeeded, so an outage can't empty the album.
    let remove = match job.prune {
        true => to_remove(&have, &want, &api.get::<Id>("/users/me")?.id),
        false => vec![],
    };
    api.change("DELETE", &album, &remove)?;
    println!("{}: {} matching, +{} -{}", job.album, want.len(), add.len(), remove.len());
    Ok(())
}

/// How long to wait for Immich at startup, and how soon to retry after a failed run.
const STARTUP_WAIT: Duration = Duration::from_secs(300);
const RETRY_AFTER_FAILURE: u64 = 300;

/// Waits until Immich answers its (unauthenticated) ping, so a sidecar started alongside
/// immich-server doesn't fail its first run and then sleep for a whole interval.
fn wait_for_immich(agent: &ureq::Agent, base: &str) {
    let url = format!("{base}/api/server/ping");
    let step = Duration::from_secs(5);
    let mut waited = Duration::ZERO;
    while let Err(e) = agent.get(&url).call() {
        if waited.is_zero() {
            eprintln!("waiting for Immich at {base}: {e}");
        }
        if waited >= STARTUP_WAIT {
            eprintln!("Immich still unreachable after {}s, trying anyway", waited.as_secs());
            return;
        }
        thread::sleep(step);
        waited += step;
    }
}

/// Seconds to sleep before the next run: retry sooner (but never later than usual) after a failure.
fn next_wait(interval: u64, failed: bool) -> u64 {
    if failed {
        interval.min(RETRY_AFTER_FAILURE)
    } else {
        interval
    }
}

fn main() -> Res<()> {
    let path = std::env::var("CONFIG").unwrap_or_else(|_| "/config/config.toml".into());
    let cfg: Config = toml::from_str(&fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?)?;
    let base = cfg.immich_url.trim_end_matches('/');
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(60)).build();
    wait_for_immich(&agent, base);
    loop {
        let mut failed = false;
        for job in &cfg.job {
            if let Err(e) = run_job(&agent, base, job) {
                eprintln!("{}: {e}", job.album);
                failed = true;
            }
        }
        if cfg.interval == 0 {
            // One-shot mode (e.g. cron): a non-zero exit code makes failures visible.
            return if failed { Err("one or more jobs failed".into()) } else { Ok(()) };
        }
        thread::sleep(Duration::from_secs(next_wait(cfg.interval, failed)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: &str, name: &str) -> Named {
        Named { id: id.into(), name: name.into() }
    }

    #[test]
    fn resolves_names_and_ids() {
        let people = [n("1", "Alice"), n("2", "Bob"), n("3", "Bob")];
        let uuid = "0b9e6d4c-1a2b-4c3d-8e9f-0123456789ab".to_string();
        assert_eq!(resolve(&people, &["alice".into(), uuid.clone()]).unwrap(), vec!["1".to_string(), uuid]);
        assert!(resolve(&people, &["Bob".into()]).is_err()); // ambiguous
        assert!(resolve(&people, &["Eve".into()]).is_err()); // unknown
    }

    #[test]
    fn retries_sooner_after_failure() {
        assert_eq!(next_wait(3600, false), 3600);
        assert_eq!(next_wait(3600, true), RETRY_AFTER_FAILURE);
        assert_eq!(next_wait(60, true), 60); // never later than the normal interval
    }

    #[test]
    fn prune_only_removes_own_photos() {
        let m = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<HashMap<_, _>>();
        let have = m(&[("keep", "me"), ("stale", "me"), ("theirs", "other")]);
        let want = m(&[("keep", "me"), ("new", "me")]);
        assert_eq!(to_remove(&have, &want, "me"), vec!["stale"]);
    }

    #[test]
    fn album_json_uses_album_name() {
        let a: Vec<Named> = serde_json::from_str(r#"[{"id":"a","albumName":"Family"}]"#).unwrap();
        assert_eq!(find(&a, "family").unwrap(), Some("a".into()));
    }
}
