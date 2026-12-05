use serde::{de::DeserializeOwned, Deserialize};
use serde_json::json;
use std::{collections::HashMap, error::Error, fs, io, path::PathBuf, thread, time::Duration};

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
    target: PathBuf,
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

#[derive(Deserialize)]
struct Person {
    id: String,
    name: String,
}
#[derive(Deserialize)]
struct People {
    people: Vec<Person>,
    #[serde(rename = "hasNextPage", default)]
    has_next_page: bool,
}
#[derive(Deserialize)]
struct Asset {
    id: String,
    #[serde(rename = "originalFileName")]
    original_file_name: String,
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
    fn get(&self, path: &str) -> Res<ureq::Response> {
        Ok(self.agent.get(&format!("{}/api{path}", self.base)).set("x-api-key", self.key).call()?)
    }
    fn post<T: DeserializeOwned>(&self, path: &str, body: serde_json::Value) -> Res<T> {
        let r = self.agent.post(&format!("{}/api{path}", self.base)).set("x-api-key", self.key).send_json(body)?;
        Ok(r.into_json()?)
    }

    fn people(&self) -> Res<Vec<Person>> {
        let mut out = vec![];
        for page in 1.. {
            let p: People = self.get(&format!("/people?withHidden=true&size=1000&page={page}"))?.into_json()?;
            out.extend(p.people);
            if !p.has_next_page {
                break;
            }
        }
        Ok(out)
    }

    /// Assets containing every person in `ids` (Immich ANDs personIds).
    fn search(&self, ids: &[String], out: &mut HashMap<String, String>) -> Res<()> {
        for page in 1.. {
            let s: Search = self.post("/search/metadata", json!({"personIds": ids, "page": page, "size": 1000}))?;
            for a in s.assets.items {
                out.insert(file_name(&a), a.id);
            }
            if s.assets.next_page.is_none() {
                break;
            }
        }
        Ok(())
    }

    fn download(&self, id: &str, dest: &PathBuf) -> Res<()> {
        let part = dest.with_file_name(format!("{}.part", dest.file_name().unwrap().to_string_lossy()));
        io::copy(&mut self.get(&format!("/assets/{id}/original"))?.into_reader(), &mut fs::File::create(&part)?)?;
        Ok(fs::rename(part, dest)?) // rename so a crash never leaves a truncated file under the real name
    }
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn resolve(people: &[Person], wanted: &[String]) -> Res<Vec<String>> {
    wanted
        .iter()
        .map(|w| {
            if is_uuid(w) {
                return Ok(w.clone());
            }
            let hits: Vec<_> = people.iter().filter(|p| p.name.eq_ignore_ascii_case(w)).collect();
            match hits[..] {
                [p] => Ok(p.id.clone()),
                [] => Err(format!("no person named '{w}'").into()),
                _ => Err(format!("several people named '{w}', use the person id").into()),
            }
        })
        .collect()
}

/// Local file name; asset id prefix avoids collisions, sanitising stops path traversal from server data.
fn file_name(a: &Asset) -> String {
    let safe: String = a.original_file_name.chars().map(|c| if matches!(c, '/' | '\\' | '\0') { '_' } else { c }).collect();
    format!("{}_{safe}", a.id)
}

fn run_job(agent: &ureq::Agent, base: &str, job: &Job) -> Res<()> {
    let api = Api { agent, base, key: &job.api_key };
    let ids = resolve(&api.people()?, &job.people)?;
    let mut want = HashMap::new();
    match job.mode {
        Mode::All => api.search(&ids, &mut want)?,
        Mode::Any => {
            for id in &ids {
                api.search(std::slice::from_ref(id), &mut want)?
            }
        }
    }
    fs::create_dir_all(&job.target)?;
    let mut added = 0;
    for (name, id) in &want {
        let dest = job.target.join(name);
        if !dest.exists() {
            api.download(id, &dest)?;
            added += 1;
        }
    }
    let mut removed = 0;
    // Only reached when every API call above succeeded, so an outage can't empty the folder.
    if job.prune {
        for e in fs::read_dir(&job.target)? {
            let e = e?;
            if e.file_type()?.is_file() && !want.contains_key(&*e.file_name().to_string_lossy()) {
                fs::remove_file(e.path())?;
                removed += 1;
            }
        }
    }
    println!("{}: {} assets, +{added} -{removed}", job.target.display(), want.len());
    Ok(())
}

fn main() -> Res<()> {
    let path = std::env::var("CONFIG").unwrap_or_else(|_| "/config/config.toml".into());
    let cfg: Config = toml::from_str(&fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?)?;
    let base = cfg.immich_url.trim_end_matches('/');
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).build();
    loop {
        for job in &cfg.job {
            if let Err(e) = run_job(&agent, base, job) {
                eprintln!("{}: {e}", job.target.display());
            }
        }
        if cfg.interval == 0 {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(cfg.interval));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: &str, name: &str) -> Person {
        Person { id: id.into(), name: name.into() }
    }

    #[test]
    fn resolves_names_and_ids() {
        let people = [p("1", "Alice"), p("2", "Bob"), p("3", "Bob")];
        let uuid = "0b9e6d4c-1a2b-4c3d-8e9f-0123456789ab".to_string();
        assert_eq!(resolve(&people, &["alice".into(), uuid.clone()]).unwrap(), vec!["1".to_string(), uuid]);
        assert!(resolve(&people, &["Bob".into()]).is_err()); // ambiguous
        assert!(resolve(&people, &["Eve".into()]).is_err()); // unknown
    }

    #[test]
    fn file_name_cannot_escape_target() {
        let a = Asset { id: "x".into(), original_file_name: "../../etc/passwd".into() };
        assert_eq!(file_name(&a), "x_.._.._etc_passwd");
    }
}
