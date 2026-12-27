use antigem_contract::*;
use antigem_engine::budget::{Budget, Resources};
use antigem_packages::{MAX_FILE, archive::Stage, source::*};
use antigem_store::Database;
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};
fn private() -> (tempfile::TempDir, Database) {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state");
    fs::create_dir(&state).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let db = Database::open(&state, Budget::new(Resources::default()).unwrap()).unwrap();
    (home, db)
}
fn parse(path: &Path) -> Source {
    Source::parse(path.to_str().unwrap(), Target::Agent).unwrap()
}
#[test]
fn one_input_is_data_only() {
    for s in [
        "owner/repo",
        "owner/repo@v1.0",
        "owner/repo --ref feature/change --path skills/example",
        "https://github.com/OWNER/REPO.git",
        "https://github.com/example/project/tree/main/skills",
        "/plugin marketplace add example/project",
        "/plugin install reviewer@team",
        "agy plugin install ./reviewer",
        "npx skills add example/project --skill reviewer",
    ] {
        Source::parse(s, Target::Agent).unwrap().validate().unwrap()
    }
    for s in [
        "",
        "https://github.com.evil.invalid/a/b",
        "https://a:pass@github.com/a/b",
        "git@github.com:a/b",
        "../../x",
        "./x/../a",
        "a/b;touch x",
        "a/b && exit",
        "a/b\nc/d",
        "$HOME/pack",
        "a/b | sh",
        "/plugin install x",
        "npx skills add a/b --yes",
        "agy plugin install ./folder --force",
        "a/b --ref x..y",
        "a/b --path foo/%2e%2e/path",
        "a/b --path /abs",
        "https://github.com/a/b/tree/a/b --ref other",
    ] {
        assert!(Source::parse(s, Target::Agent).is_err(), "{s}")
    }
    let source = Source::parse(
        "https://github.com/Example/Repo/tree/feature/slug/skills",
        Target::Agent,
    )
    .unwrap();
    assert!(matches!(
        source.origin,
        Origin::GitHub {
            tree_hint: true,
            ..
        }
    ));
    assert_eq!(source.canonical(), "https://github.com/example/repo");
    let exact = Source::parse(
        "https://github.com/example/repo/tree/feature/slug/skills --ref feature/slug --path skills",
        Target::Agent,
    )
    .unwrap();
    assert!(matches!(
        exact.origin,
        Origin::GitHub {
            tree_hint: false,
            ..
        }
    ));
}
fn tarball(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = tar::Builder::new(vec![]);
    for (name, body) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        writer.append_data(&mut header, name, *body).unwrap();
    }
    writer.into_inner().unwrap()
}
fn zipball(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, body) in files {
        writer
            .start_file(
                *name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(body).unwrap();
    }
    writer.finish().unwrap().into_inner()
}
#[cfg(unix)]
#[test]
fn local_tar_and_zip_preserve_the_same_identity() {
    let (home, db) = private();
    let root = home.path().join("source");
    fs::create_dir_all(root.join("skills/rust")).unwrap();
    let files: [(&str, &[u8]); 2] = [
        (
            "skills/rust/SKILL.md",
            b"---\nname: rust\ndescription: Rust\n---\nReview",
        ),
        ("README.md", b"plain text"),
    ];
    for (key, body) in files {
        fs::write(root.join(key), body).unwrap()
    }
    let source = Stage::local(&db, parse(&root)).unwrap();
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
    gz.write_all(&tarball(&files)).unwrap();
    for data in [tarball(&files), zipball(&files), gz.finish().unwrap()] {
        let file = home.path().join("archive");
        fs::write(&file, data).unwrap();
        let mut stage = Stage::local(&db, parse(&file)).unwrap();
        assert_eq!(stage.digest(), source.digest());
        assert_eq!(stage.read("README.md", 12).unwrap(), b"plain text");
        assert_eq!(stage.read("README.md", 2), Err(Error::TooLarge));
    }
}
#[cfg(unix)]
#[test]
fn reject_links_and_dangerous_archive_names() {
    let (home, db) = private();
    let tree = home.path().join("tree");
    fs::create_dir(&tree).unwrap();
    let file = home.path().join("archive");
    fs::write(&file, b"a").unwrap();
    std::os::unix::fs::symlink(&file, tree.join("link")).unwrap();
    assert!(Stage::local(&db, parse(&tree)).is_err());
    fs::remove_file(tree.join("link")).unwrap();
    fs::hard_link(&file, tree.join("hard")).unwrap();
    assert!(Stage::local(&db, parse(&tree)).is_err());
    fs::remove_file(tree.join("hard")).unwrap();
    let mut special = tar::Builder::new(vec![]);
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Symlink);
    h.set_mode(0o755);
    h.set_size(0);
    h.set_link_name("/outside").unwrap();
    h.set_cksum();
    special
        .append_data(&mut h, "link", std::io::empty())
        .unwrap();
    let mut truncated = tarball(&[("a", b"xyz")]);
    truncated.truncate(514);
    for blob in [
        zipball(&[("../escaped", b"a")]),
        zipball(&[("/bad", b"a")]),
        tarball(&[("a", b"x"), ("a", b"y")]),
        tarball(&[("a", b"x"), ("a/b", b"")]),
        tarball(&[("a/one", b""), ("A/two", b"")]),
        tarball(&[("café", b""), ("cafe\u{301}", b"")]),
        zipball(&[("nested/con.txt", b"x")]),
        special.into_inner().unwrap(),
        truncated,
        zipball(&[("bomb", &vec![0; MAX_FILE as usize + 1])]),
        vec![0, 1, 2, 3],
    ] {
        fs::write(&file, blob).unwrap();
        assert!(Stage::local(&db, parse(&file)).is_err())
    }
    assert!(!home.path().join("escaped").exists());
    assert_eq!(db.budget().stats().leases, 1);
}

#[tokio::test]
async fn moving_ref_and_private_redirect_are_bound() {
    use antigem_packages::repository::*;
    use std::{future::Future, pin::Pin, sync::Mutex};
    struct Fixture {
        seen: Mutex<Vec<Purpose>>,
        ambiguous: bool,
        evil: bool,
    }
    impl Fetch for Fixture {
        fn get<'a>(
            &'a self,
            r: Request<'a>,
            out: &'a mut fs::File,
        ) -> Pin<Box<dyn Future<Output = Result<Reply>> + 'a>> {
            Box::pin(async move {
                self.seen.lock().unwrap().push(r.purpose);
                let mut reply = Reply {
                    status: 200,
                    location: None,
                };
                let sha = "a".repeat(40);
                assert_eq!(r.credential().is_some(), r.purpose != Purpose::Download);
                match r.purpose {
                    Purpose::Commit => {
                        if r.url.ends_with("main") || self.ambiguous {
                            out.write_all(sha.as_bytes()).unwrap()
                        } else {
                            reply.status = 404
                        }
                    }
                    Purpose::Archive => {
                        assert!(r.url.ends_with(&sha));
                        reply.status = 302;
                        let host = if self.evil {
                            "invalid.example"
                        } else {
                            "codeload.github.com"
                        };
                        reply.location = Some(
                            format!(
                                "https://{host}/team/addons/legacy.tar.gz/{sha}?token=synthetic"
                            )
                            .into(),
                        );
                    }
                    Purpose::Download => out
                        .write_all(&tarball(&[
                            ("repo-sha/skills/review/SKILL.md", b"review"),
                            ("repo-sha/elsewhere", b"excluded"),
                        ]))
                        .unwrap(),
                }
                Ok(reply)
            })
        }
    }
    let (_dir, db) = private();
    for (ambiguous, evil) in [(false, false), (true, false), (false, true)] {
        let peer = Fixture {
            seen: Mutex::default(),
            ambiguous,
            evil,
        };
        let source = Source::parse(
            "https://github.com/team/addons/tree/main/skills",
            Target::Agent,
        )
        .unwrap();
        let preview = Preview::new(source, Some(RequestId::new("one").unwrap())).unwrap();
        let approval = preview.approval.clone();
        let stage = preview
            .authorize(&approval, Some("private-fixture".into()))
            .unwrap()
            .stage(&db, &peer)
            .await;
        if ambiguous {
            assert!(matches!(stage, Err(Error::RequestConflict)))
        } else if evil {
            assert!(matches!(stage, Err(Error::Denied)))
        } else {
            let stage = stage.unwrap();
            assert_eq!(stage.revision(), "a".repeat(40));
            assert_eq!(
                stage.entries().map(|v| v.path.as_str()).collect::<Vec<_>>(),
                vec!["review/SKILL.md"]
            );
        }
        assert_eq!(
            peer.seen.lock().unwrap().contains(&Purpose::Download),
            !ambiguous && !evil
        );
    }
}
