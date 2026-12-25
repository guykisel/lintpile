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
    missing = object()
    mode = cfg.get("mode", missing)
    if mode is not missing:
        use(mode)

    # ok: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        cfg["mode"] = None

    # ok: smells/python-lbyl-dict-lookup
    if "count" in cfg:
        cfg["count"] += 1

    # ok: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        del cfg["mode"]

    # ok: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        cfg["mode"], other = ("windowed", 2)

    # ok: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        for cfg["mode"] in ("windowed", "borderless"):
            task()

    # ok: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        use([task() for cfg["mode"] in ("windowed", "borderless")])

    # ruleid: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        cfg["previous"] = cfg["mode"]

    # ok: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        other = cfg["mode"] = None

    # ruleid: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        other = mode = cfg["mode"]

    # ok: smells/python-lbyl-dict-lookup
    if "stream" in cfg:
        with open(path) as cfg["stream"]:
            task()

    # ruleid: smells/python-lbyl-dict-lookup
    if "stream" in cfg:
        with cfg["stream"] as stream:
            use(stream)

    # ok: smells/python-lbyl-dict-lookup
    if "mode" in cfg:
        # use(cfg["mode"])
        use('cfg["mode"]')
        use(os.environ["mode"])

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


def test_tautology(x, it, obj):
    # ruleid: smells/python-tautological-assert
    assert True
    # ruleid: smells/python-tautological-assert
    assert x == x
    # ok: smells/python-tautological-assert
    assert x == 42
    # ruleid: smells/python-tautological-assert
    self.assertEqual(x, x)
    # ruleid: smells/python-tautological-assert
    assert 42 == 42
    # ruleid: smells/python-tautological-assert
    self.assertEqual("same", "same")
    # ok: smells/python-tautological-assert
    assert next(it) == next(it)
    # ok: smells/python-tautological-assert
    self.assertEqual(next(it), next(it))
    # ok: smells/python-tautological-assert
    assert obj.value == obj.value
    # ok: smells/python-tautological-assert
    self.assertEqual(obj[0], obj[0])
    # ok: smells/python-tautological-assert
    assert f"{next(it)}" == f"{next(it)}"
    # ok: smells/python-tautological-assert
    assert float("nan") == float("nan")
    # ok: smells/python-tautological-assert
    assert x != x
    # ok: smells/python-tautological-assert
    self.assertEqual(x, obj)


def copy_items(items):
    # ruleid: smells/python-identity-comprehension
    copied = [item for item in items]
    # ok: smells/python-identity-comprehension
    filtered = [item for item in items if item]
    # ok: smells/python-identity-comprehension
    transformed = [item.name for item in items]
    # ok: smells/python-identity-comprehension
    example = "[item for item in items]"
    # ok: smells/python-identity-comprehension
    # [item for item in items]
    return copied, filtered, transformed

def custom(breakpoint: object = None):
    # ok: smells/python-breakpoint
    breakpoint()
    def inner():
        # ok: smells/python-breakpoint
        breakpoint()
    return inner


# ruleid: smells/python-breakpoint
def default_value(breakpoint=breakpoint()):
    # ok: smells/python-breakpoint
    breakpoint()


def typed(breakpoint: object):
    # ok: smells/python-breakpoint
    breakpoint()


def plain(breakpoint):
    # ok: smells/python-breakpoint
    breakpoint()


def other(callback=breakpoint):
    # ruleid: smells/python-breakpoint
    breakpoint()


def local_alias():
    breakpoint = print
    # ok: smells/python-breakpoint
    breakpoint()

    def captured():
        # ok: smells/python-breakpoint
        breakpoint()

    return captured


def outer(breakpoint):
    def use_global():
        global breakpoint
        # ruleid: smells/python-breakpoint
        breakpoint()

    def use_closure():
        global other
        # ok: smells/python-breakpoint
        breakpoint()

    # ok: smells/python-breakpoint
    breakpoint()
    return use_global, use_closure


def unrelated():
    def nested():
        breakpoint = print
        # ok: smells/python-breakpoint
        breakpoint()

    other = print
    # ruleid: smells/python-breakpoint
    breakpoint()
    return other, nested


# ok: smells/python-breakpoint
callback = lambda breakpoint: breakpoint()
