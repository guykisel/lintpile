fn named_fixture() -> Result<(), Error> {
    other.env_remove("GIT_DIR");
    let temp = tempfile::tempdir()?;
    let root = temp.path().to_str().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
    };
    // ruleid: project/git-fixture-env
    git(&["init", "-q"]);
    Ok(())
}

fn inline() {
    let dir = tempfile::tempdir().unwrap();
    /* game checkout */
    let cwd = dir.path();
    // ruleid: project/git-fixture-env
    Command::new("git").current_dir(cwd).arg("init").status().unwrap();
}

fn isolated() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    // ok: project/git-fixture-env
    Command::new("git").current_dir(cwd).env_clear().arg("init").status().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    // ok: project/git-fixture-env
    fixture_command(cwd, "git").arg("init").status().unwrap();
}

fn read_index() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    // ok: project/git-fixture-env
    Command::new("git").current_dir(cwd).arg("status").output().unwrap();
    // ok: project/git-fixture-env
    Command::new("git").args(["diff", "--cached"]).output().unwrap();
}

fn caller(cwd: &Path) {
    // ok: project/git-fixture-env
    Command::new("git").current_dir(cwd).arg("init").status().unwrap();
}

fn guarded() -> Result<(), Error> {
    if !keys.is_empty() {
        let mut child = Command::new(std::env::current_exe()?);
        for key in keys { child.env_remove(key); }
        child.status()?;
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let cwd = dir.path();
    // ok: project/git-fixture-env
    Command::new("git").current_dir(cwd).arg("init").output()?;
    Ok(())
}

fn different_targets(other: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    // ok: project/git-fixture-env
    Command::new("git").current_dir(other).arg("init").status().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    // ok: project/git-fixture-env
    let deferred = || Command::new("git").current_dir(cwd).arg("init").status();
}

fn read_only() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path();
    let run = |flags: &[&str]| {
        let result = Command::new("git").current_dir(path).args(flags).output().unwrap();
        assert!(result.status.success());
    };
    // ok: project/git-fixture-env
    run(&["diff", "--cached"]);
}

fn different_helper() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path();
    let run = |flags: &[&str]| {
        let result = Command::new("git").current_dir(path).args(flags).output().unwrap();
        assert!(result.status.success());
    };
    // ok: project/git-fixture-env
    isolated(&["init", "-q"]);
}

fn unrelated_exit() -> Result<(), Error> {
    if skip { return Ok(()); }
    let dir = tempfile::tempdir()?;
    let cwd = dir.path();
    // ruleid: project/git-fixture-env
    Command::new("git").current_dir(cwd).arg("init").output()?;
    Ok(())
}

fn unrelated_process() -> Result<(), Error> {
    if check_version {
        Command::new(std::env::current_exe()?).arg("--version").status()?;
    }
    let dir = tempfile::tempdir()?;
    let cwd = dir.path();
    // ruleid: project/git-fixture-env
    Command::new("git").current_dir(cwd).arg("init").output()?;
    Ok(())
}

fn cleaned_runner() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let git = |args: &[&str]| {
        let output = Command::new("git").current_dir(path)
            .env_clear().args(args).output().unwrap();
        assert!(output.status.success());
    };
    // ok: project/git-fixture-env
    git(&["init"]);
}

fn intervening(other: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    checkpoint();
    // ruleid: project/git-fixture-env
    Command::new("git").current_dir(cwd).arg("init").status().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    checkpoint();
    // ok: project/git-fixture-env
    Command::new("git").current_dir(other).arg("init").status().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let cwd = other;
    // ok: project/git-fixture-env
    Command::new("git").current_dir(cwd).arg("init").status().unwrap();
}
