# Share syntax, not compiled kind IDs, between grammars.
- id: lintpile-script-call
  language: JavaScript
  arguments: [CALLEE]
  rule: &ecma_call
    kind: call_expression
    all:
      - has:
          field: function
          matches: CALLEE
      # Tagged templates are also call_expression nodes.
      - has:
          field: arguments
          kind: arguments
- id: lintpile-script-call
  language: TypeScript
  arguments: [CALLEE]
  rule: *ecma_call
- id: lintpile-script-call
  language: Python
  arguments: [CALLEE]
  rule:
    kind: call
    has: &callee
      field: function
      matches: CALLEE
- id: lintpile-script-call
  language: CSharp
  arguments: [CALLEE]
  rule:
    kind: invocation_expression
    has: *callee
