//! Tests of the sites that a plugin's service reaches.

use super::*;

/// `sites` of the sidecar `name`, in an entry of `projects` or not.
fn sidecar(name: &str, sites: &str) -> String {
    format!("{name} = {{ url = \"https://example.com/x\", sites = {sites} }}\n")
}

/// The plugin of [`CONFIG`] with two sidecars and `projects`.
fn world(projects: &str) -> World {
    let (one, two) = (
        sidecar("one", "[\"one.example.com\"]"),
        sidecar("two", "[\"two.example.com\", \"api.example.com\"]"),
    );
    World::new(&format!("[config.agents]\n{one}{two}{projects}"))
}

fn names(sites: &BTreeSet<Site>) -> Vec<&str> {
    sites.iter().map(Site::as_str).collect()
}

/// An entry for `path` with these tables of sidecars.
fn entry(path: &str, sidecars: &str) -> String {
    format!("[[projects]]\npath = \"{{base}}/{path}\"\n[projects.config.agents]\n{sidecars}")
}

#[test]
fn it_reaches_the_plugins_sites_and_those_of_the_sidecars() {
    let all = ["api.example.com", "one.example.com", "two.example.com"];
    let access = world("").resolve("work/repo").unwrap();
    assert_eq!(names(&access.sites), all);

    // Also of one that the user installed, which has no `url`.
    let local = "local = { sites = [\"local.example.com\"] }\n";
    let access = world(local).resolve("work/repo").unwrap();
    assert!(names(&access.sites).contains(&"local.example.com"));

    // And of those under another key.
    let tool = "[config.tools]\ntool = { sites = [\"tool.example.com\"] }\n";
    let access = world(tool).resolve("work/repo").unwrap();
    assert!(names(&access.sites).contains(&"tool.example.com"));

    let one = entry("work/repo", &sidecar("one", "[\"else.example.com\"]"));
    let world = world(&one);
    let access = world.resolve("work/repo").unwrap();
    assert_eq!(
        names(&access.sites),
        ["api.example.com", "else.example.com"]
    );
    assert_eq!(names(&world.resolve("work/other").unwrap().sites), all);
}

#[test]
fn a_wrong_site_starts_nothing_and_is_named() {
    for (sites, why) in [
        ("[\"https://one.example.com\"]", "`https://one.example.com`"),
        ("[\"localhost\"]", "`localhost`"),
        ("\"one.example.com\"", "sites"),
    ] {
        let world = world(&sidecar("three", sites));
        let refused = world.refusal("work/repo");
        assert!(refused.contains("demo/three"), "{refused}");
        assert!(refused.contains(why), "{refused}");
    }
}

/// Why: the service of the repository would reach the site in that folder too.
#[test]
fn a_folder_with_fewer_sites_starts_none() {
    let less = entry("work/repo/sub", &sidecar("one", "[\"one.example.com\"]"));
    let refused = world(&less).refusal("work/repo");
    assert!(refused.contains("`two.example.com`"), "{refused}");
    assert!(refused.contains("/work/repo/sub,"), "{refused}");
}

/// An entry whose path goes through a link takes away and never gives.
#[test]
fn an_entry_through_a_link_only_takes_sites_away() {
    let sidecars = sidecar("one", "[\"one.example.com\", \"else.example.com\"]");
    let world = world(&entry("link", &sidecars));
    symlink(world.at("work/repo"), world.at("link")).unwrap();
    let access = world.resolve("work/repo").unwrap();
    assert_eq!(names(&access.sites), ["api.example.com", "one.example.com"]);
}

#[test]
fn a_sign_in_takes_a_site_and_open_links() {
    let mut with = world("");
    assert!(!with.resolve("work/repo").unwrap().sign_in);
    with.spec.allow.push(Capability::OpenLinks);
    assert!(with.resolve("work/repo").unwrap().sign_in);

    with.spec.sites.clear();
    with.spec.config.clear();
    assert!(!with.resolve("work/repo").unwrap().sign_in);

    // Not where a folder it reaches doesn't let the plugin send the user away.
    let less = "[[projects]]\npath = \"{base}/work/repo/sub\"\nallow = [\"ui\"]\n\
        [projects.service]\nallow = [\"project-read\", \"exec\", \"listen-local\"]\n";
    let mut with = world(less);
    with.spec.allow.push(Capability::OpenLinks);
    assert!(!with.resolve("work/repo").unwrap().sign_in);
}

/// While it runs, a change of the user's only takes sites away.
#[test]
fn the_sites_left_are_those_that_every_folder_still_gives() {
    let started = world("");
    let left = |now: &str| {
        let now = {
            let text = format!("{CONFIG}{now}").replace("{base}", started.base.to_str().unwrap());
            let mut spec: PluginSpec = toml::from_str(&text).unwrap();
            "demo".clone_into(&mut spec.name);
            spec
        };
        started.with("work/repo", |request| {
            let access = ServiceAccess::resolve(request).unwrap();
            access.sites_left(&ServiceRequest {
                spec: &now,
                ..*request
            })
        })
    };
    let one = sidecar("one", "[\"one.example.com\", \"new.example.com\"]");
    let agents = format!("[config.agents]\n{one}");
    assert_eq!(
        names(&left(&agents)),
        ["api.example.com", "one.example.com"]
    );
    let closed = "[[projects]]\npath = \"{base}/work/repo/sub\"\nsites = []\n";
    let now = format!("{agents}{closed}");
    assert_eq!(names(&left(&now)), ["one.example.com"]);
    let off = "[[projects]]\npath = \"{base}/work/repo\"\nallow = []\n";
    assert_eq!(names(&left(&format!("{agents}{off}"))), [""; 0]);
    let wrong = format!("[config.agents]\n{}", sidecar("one", "[\"no site\"]"));
    assert_eq!(names(&left(&wrong)), [""; 0]);
}
