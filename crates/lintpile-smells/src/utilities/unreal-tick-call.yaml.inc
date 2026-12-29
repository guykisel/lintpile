id: lintpile-unreal-tick-call
language: Cpp
arguments: [CALLEE]
rule:
  all:
    - matches:
        lintpile-cpp-direct-call:
          CALLEE: {matches: CALLEE}
    - matches: lintpile-unreal-tick-site
