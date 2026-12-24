def build(target):
    # ruleid: studio/explicit-cook-target
    cook_assets()
    # ok: studio/explicit-cook-target
    cook_assets(target)
    # ok: studio/explicit-cook-target
    description = "cook_assets()"
    return description
