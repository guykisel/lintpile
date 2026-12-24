local function compute(x)
  if x < 0 then
    -- ruleid: smells/lua-todo-error
    error("TODO: handle negative inputs")
  end
  -- ok: smells/lua-todo-error
  error("invalid input")
end
