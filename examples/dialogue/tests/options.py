# ruleid: dialogue/copied-guard
pair(option("map", "map", "map", "map"), option("compass", "map", "compass", "compass"))
# ok: dialogue/copied-guard
pair(option("map", "map", "map", "map"), option("compass", "map", "compass", "map"))
# ok: dialogue/copied-guard
pair(option("map", "map", "map", "map"), option("compass", "compass", "compass", "compass"))
# ok: dialogue/copied-guard
pair(option("map", "map", "map", "map"), option("map", "map", "map", "map"))
