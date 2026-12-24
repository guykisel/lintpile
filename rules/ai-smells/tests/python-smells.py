import os


def run(task, cfg, path):
    try:
        task()
    # ruleid: smells/python-empty-except
    except ValueError:
        pass

    try:
        task()
    # ok: smells/python-empty-except
    except ValueError as err:
        print(err)

    # ruleid: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        use(cfg["mode"])

    # ok: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        use(cfg["platform"])

    # ok: smells/python-lbyl-dict-lookup
    mode = cfg.get("mode")
    if mode is not None:
        use(mode)

    # ruleid: smells/python-lbyl-path-exists-open
    if os.path.exists(path):
        with open(path) as f:
            use(f.read())

    # ruleid: smells/python-breakpoint
    breakpoint()
    # ruleid: smells/python-breakpoint
    value = breakpoint()
    # ok: smells/python-breakpoint, smells/python-not-implemented, smells/python-lbyl-path-exists-open
    print(value)

    # ruleid: smells/python-not-implemented
    raise NotImplementedError("todo")


def test_tautology(x):
    # ruleid: smells/python-tautological-assert
    assert True
    # ruleid: smells/python-tautological-assert
    assert x == x
    # ok: smells/python-tautological-assert
    assert x == 42
    # ruleid: smells/python-tautological-assert
    self.assertEqual(x, x)
