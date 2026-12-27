use super::*;
use antigem_packages::repository::{Fetch, Preview, Purpose, Reply, Request};
use std::{cell::Cell, future::Future, pin::Pin};
struct Remote {
    calls: Cell<usize>,
}
impl Fetch for Remote {
    fn get<'a>(
        &'a self,
        r: Request<'a>,
        out: &'a mut fs::File,
    ) -> Pin<Box<dyn Future<Output = Result<Reply>> + 'a>> {
        Box::pin(async move {
            self.calls.set(self.calls.get() + 1);
            assert!(r.credential().is_none());
            match r.purpose {
                Purpose::Commit => {
                    assert_eq!(
                        r.url,
                        "https://api.github.com/repos/team/tools/commits/main"
                    );
                    out.write_all("f".repeat(40).as_bytes()).unwrap()
                }
                Purpose::Archive => {
                    assert_eq!(
                        r.url,
                        format!(
                            "https://api.github.com/repos/team/tools/tarball/{}",
                            "f".repeat(40)
                        )
                    );
                    let name = "team-sha/nested/skills/check/SKILL.md";
                    let body = skill("check");
                    let mut tar = tar::Builder::new(out);
                    let mut header = tar::Header::new_gnu();
                    header.set_mode(0o644);
                    header.set_size(body.len() as u64);
                    tar.append_data(&mut header, name, body.as_bytes()).unwrap();
                    tar.finish().unwrap()
                }
                _ => return Err(Error::Denied),
            }
            Ok(Reply {
                status: 200,
                location: None,
            })
        })
    }
}
pub(super) fn run(root: &Path, db: &Database, lib: &Library, o: &mut Observed) -> Check {
    for (name, path) in [
        ("team", ".claude-plugin/marketplace.json"),
        ("group", ".agents/plugins/marketplace.json"),
    ] {
        let dir = folder(root, name);
        let location = if name == "team" {
            json!("./plugins/review")
        } else {
            json!({"source":"local","path":"./plugins/review"})
        };
        put(&dir,path,json!({"name":name,"plugins":[{"name":"review","source":location},{"name":"remote","source":{"source":"github","repo":"team/tools","ref":"main","path":"nested"}},{"name":"cycle","source":format!("marketplace:cycle@{name}")}]}).to_string());
        put(&dir, "plugins/review/skills/a/SKILL.md", skill("a"));
        let alias = id(name);
        let stage = lib.stage(&alias, &mut inspect(db, &dir).unwrap()).unwrap();
        let keys = [
            "marketplace:review".to_owned(),
            "marketplace:remote".into(),
            "marketplace:cycle".into(),
        ];
        let mut epoch = lib
            .activate(
                &alias,
                &stage.digest,
                stage.expected_generation,
                &keys,
                false,
            )
            .unwrap();
        let input = |item: &str| {
            Source::parse(&format!("/plugin install {item}@{name}"), Target::Agent).unwrap()
        };
        o.check(
            lib.resolve_marketplace(input("review")).is_err(),
            "an installed marketplace cannot activate its own entry",
        )?;
        for k in keys {
            epoch = lib
                .enable(&alias, &stage.digest, &k, epoch, Consent::Marketplace)
                .unwrap()
        }
        o.check(
            matches!(
                lib.resolve_marketplace(input("cycle")),
                Err(Error::RequestConflict)
            ),
            "self-reference stops at cycle",
        )?;
        let package = lib
            .resolve_marketplace(input("review"))
            .unwrap()
            .inspect(lib, None, None)
            .unwrap();
        o.check(
            package.report().components.contains_key("skill:a")
                && package.report().header.provenance.parent.is_some(),
            "bound offline subdirectory with market lineage",
        )?;
        let external = lib.resolve_marketplace(input("remote")).unwrap();
        let peer = Remote {
            calls: Cell::new(0),
        };
        let preview = Preview::new(external.fetch_source().unwrap().clone(), None).unwrap();
        let stamp = preview.approval.clone();
        let download = preview.authorize(&stamp, None).unwrap();
        let fetched = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(download.stage(db, &peer))
            .unwrap();
        let result = external.inspect(lib, Some(fetched), None).unwrap();
        o.check(
            peer.calls.get() == 2
                && result.report().header.provenance.revision == "f".repeat(40)
                && result.report().components.contains_key("skill:check"),
            "separately approved branch and immutable archive, synthetic transport only",
        )?;
    }
    o.metrics = json!({"markets":2,"fixtureFetches":4,"network":0,"activation":false});
    Ok(())
}
