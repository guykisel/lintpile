id: lintpile-unreal-tick-site
language: Cpp
rule:
  inside:
    field: body
    kind: function_definition
    stopBy:
      any:
        - kind: function_definition
        - kind: sizeof_expression
        - kind: decltype
        - kind: requires_expression
        # The C++ grammar parses noexcept(expr) as a call.
        - kind: call_expression
          has:
            field: function
            kind: identifier
            regex: '^noexcept$'
        - kind: lambda_expression
          not:
            inside:
              kind: call_expression
              field: function
    has:
      field: declarator
      kind: function_declarator
      has:
        field: declarator
        any:
          - any:
              - kind: identifier
              - kind: field_identifier
            matches: tick-name
          - kind: qualified_identifier
            has:
              field: name
              stopBy: end
              kind: identifier
              matches: tick-name
utils:
  tick-name:
    regex: "^(Tick|TickComponent)$"
