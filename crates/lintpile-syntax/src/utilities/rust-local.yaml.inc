id: lintpile-rust-local
language: Rust
arguments: [NAME, DECLARATION]
rule:
  follows:
    # Stop at the first other statement, including any newer declaration,
    # assignment or macro. Only skip standalone calls like checkpoint().
    stopBy:
      not:
        any:
          - kind: line_comment
          - kind: block_comment
          - kind: expression_statement
            has:
              kind: call_expression
              pattern: $_()
              has:
                field: function
                kind: identifier
    kind: let_declaration
    all:
      - has:
          field: pattern
          kind: identifier
          matches: NAME
      - matches: DECLARATION
