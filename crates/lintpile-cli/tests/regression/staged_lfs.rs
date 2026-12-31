use super::{catalog, png_findings, registration, staged_findings, TestRepo, Value};

const LFS_CONFIG: &[u8] = b"[rules]\n'files/git-lfs-pointer' = 'info'\n";
const POINTER: &[u8] = b"version https://git-lfs.github.com/spec/v1\noid sha256:6667b2d1aab6a00caa5aee5af8ad9f1465e567abf1c209d15727d57b3e8f6e5f\nsize 5\n";

fn lfs_findings(repo: &TestRepo) -> Vec<Value> {
    staged_findings(repo.root(), "files/git-lfs-pointer")
}

#[test]
fn staged_lfs_pairs_exact_blobs_with_versioned_filters() {
    let mut malformed = POINTER.to_vec();
    malformed[POINTER.len() - 2] = b'X';
    let repo = TestRepo::new(&[
        ("tracked.dat", POINTER),
        ("example", POINTER),
        ("raw.dat", b"data\n"),
        ("plain", b"data\n"),
        ("empty.dat", b""),
        ("bad.dat", &malformed),
        ("bad", &malformed),
        ("prefix", &POINTER[..POINTER.len() - 1]),
    ]);
    // Stage bytes first; no fixture needs a clean or smudge filter.
    repo.git(&["add", "."]);
    repo.write_files(&[(
        ".gitattributes",
        b"*.dat filter=lfs\nraw.dat !filter\nraw.dat\tfilter=lfs\n",
    )]);
    repo.git(&["add", ".gitattributes"]);
    assert_eq!(lfs_findings(&repo), Vec::<Value>::new());
    repo.write_files(&[("lintpile.toml", LFS_CONFIG)]);
    repo.git(&["add", "lintpile.toml"]);
    repo.write_files(&[
        ("example", b"data\n"),
        ("raw.dat", POINTER),
        (".gitattributes", b"# contrary checkout\n"),
    ]);
    let hits = lfs_findings(&repo);
    assert_eq!(hits.len(), 3, "{hits:?}");
    for (hit, path) in hits.iter().zip(["bad.dat", "example", "raw.dat"]) {
        assert_eq!(hit["location"]["path"], path);
        assert_eq!(
            hit["message"].as_str().unwrap().contains("without"),
            path == "example"
        );
        assert_eq!(hit["severity"], "info");
        assert!(hit["fix"].is_null());
    }
    let rules = catalog(repo.root());
    let rule = registration(&rules, &hits[0]);
    assert_eq!(rule["maturity"], "experimental");
    assert_eq!(rule["fixable"], false);
    assert_eq!(repo.git_bytes(&["show", ":example"]), POINTER);
}

#[test]
fn staged_lfs_rechecks_only_affected_unchanged_paths_alongside_png() {
    let repo = TestRepo::new(&[
        ("lintpile.toml", LFS_CONFIG),
        ("Art/a.png", POINTER),
        ("Art/keep.png", POINTER),
        ("Art/old.dat", b"data\n"),
        ("Art/large", &[42; 1024]),
        ("Art/tile.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
        ("Art/.gitattributes", b"# inherited\n"),
    ]);
    repo.git(&["add", "."]);
    repo.write_files(&[(
        ".gitattributes",
        b"*.png filter=lfs -text\n*.dat filter=lfs\n",
    )]);
    repo.git(&["add", ".gitattributes"]);
    repo.commit_fixture("base");
    let attrs = "Art/.gitattributes";
    repo.write_files(&[(
        attrs,
        b"a.png !filter -text\nlarge filter=lfs\ntile.png !filter text eol=crlf\n",
    )]);
    repo.git(&["add", attrs]);
    repo.write_files(&[
        (attrs, b"# inherited\n"),
        (".git/info/attributes", b"*.png filter=lfs -text\n"),
    ]);
    let hits = lfs_findings(&repo);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(hits[0]["location"]["path"], "Art/a.png");
    assert_eq!(hits[1]["location"]["path"], "Art/large");
    let png = png_findings(repo.root());
    assert_eq!(png.len(), 1);
    assert_eq!(png[0]["location"]["path"], "Art/tile.png");
    repo.write_files(&[(attrs, b"*.png filter=lfs -text\n")]);
    repo.git(&["add", attrs]);
    assert_eq!(lfs_findings(&repo), Vec::<Value>::new());
    assert_eq!(png_findings(repo.root()), Vec::<Value>::new());
    repo.git(&["rm", "--cached", "-f", ".gitattributes"]);
    repo.git(&["rm", "--cached", "-f", attrs]);
    let removed = lfs_findings(&repo);
    assert_eq!(removed.len(), 2);
    assert_eq!(removed[0]["location"]["path"], "Art/a.png");
    assert_eq!(removed[1]["location"]["path"], "Art/keep.png");
    for config in [
        "[workspace]\nexclude = ['Art/*.png']\n[rules]\n'files/git-lfs-pointer' = 'info'\n",
        "[linters.files]\nenabled = false\n[rules]\n'files/git-lfs-pointer' = 'info'\n",
        "[rules]\n'files/git-lfs-pointer' = 'off'\n",
    ] {
        repo.write_files(&[("lintpile.toml", config.as_bytes())]);
        repo.git(&["add", "lintpile.toml"]);
        assert_eq!(lfs_findings(&repo), Vec::<Value>::new());
    }
}
