local function compute(x)
  if x < 0 then
    -- ruleid: smells/lua-todo-error
    error("TODO: handle negative inputs")
  end
  -- ok: smells/lua-todo-error
  error("invalid input")
end

-- ruleid: smells/lua-todo-error
error("TODO")

-- ruleid: smells/lua-todo-error
error('not implemented')

-- ruleid: smells/lua-todo-error
error("Unimplemented!")

-- ok: smells/lua-todo-error
error("Todos missing")

-- ok: smells/lua-todo-error
error("Todos los archivos")

-- ok: smells/lua-todo-error
error("AutoDo")

-- ok: smells/lua-todo-error
error("TODO_ITEM")

-- ok: smells/lua-todo-error
error(todo)

-- ok: smells/lua-todo-error
error("File missing")
