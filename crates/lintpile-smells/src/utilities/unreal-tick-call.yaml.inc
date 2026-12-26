id: lintpile-unreal-tick-call
language: Cpp
arguments: [CALLEE]
rule:
  kind: call_expression
  has:
    field: function
    any:
      - matches: direct-name
      - kind: qualified_identifier
        regex: '^::'
        has:
          field: name
          matches: direct-name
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
  direct-name:
    matches: CALLEE
    any:
      - kind: identifier
      - kind: template_function
