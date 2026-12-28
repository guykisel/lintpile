def lookup(scores, key, keys, tables, slots, indices, levels, stack):
    # ruleid: smells/python-lbyl-dict-lookup
    if key.strip() in scores:
        print(scores[key.strip()])

    # ok: smells/python-lbyl-dict-lookup
    if next(keys) in scores:
        print(scores[next(keys)])

    # ok: smells/python-lbyl-dict-lookup
    if key in next(tables):
        print(next(tables)[key])

    # ok: smells/python-lbyl-dict-lookup
    if slots[next(indices)] in scores:
        print(scores[slots[next(indices)]])

    # ok: smells/python-lbyl-dict-lookup
    if key in levels[stack.pop()]:
        print(levels[stack.pop()][key])

    # ok: smells/python-lbyl-dict-lookup
    if stack.pop() in scores:
        print(scores[stack.pop()])
