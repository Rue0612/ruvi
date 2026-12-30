; A call to an uppercase name makes a value of an enum or a struct: `Some(1)`.

((call_expression
  function: [
    (identifier) @constructor
    (scoped_identifier
      name: (identifier) @constructor)
  ])
  (#match? @constructor "^[A-Z]"))
