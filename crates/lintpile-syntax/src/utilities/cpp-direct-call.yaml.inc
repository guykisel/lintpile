id: lintpile-cpp-direct-call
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
utils:
  direct-name:
    matches: CALLEE
    any:
      - kind: identifier
      - kind: template_function
