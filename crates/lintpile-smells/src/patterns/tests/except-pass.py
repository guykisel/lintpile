def run(task, record):
    try:
        task()
    # ok: smells/python-empty-except
    except ValueError:
        pass
        record()

    try:
        task()
    # ruleid: smells/python-empty-except
    except ValueError:
        pass  # intentional
