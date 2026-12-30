; Names go by their case and place: the tree doesn't say what they are.

; A call to an uppercase name makes a value of an enum or a struct: `Row(1)`.
((call_expression
  function: [
    (identifier) @constructor
    (scoped_identifier
      name: (identifier) @constructor)
  ])
  (#match? @constructor "^[A-Z]"))

; An uppercase name after a type is one of its variants: `Kind::Small`.
((scoped_identifier
  path: [
    (identifier) @_enum
    (scoped_identifier
      name: (identifier) @_enum)
    (generic_type
      type: (type_identifier) @_enum)
  ]
  name: (identifier) @type.enum.variant)
  (#match? @_enum "^[A-Z]")
  (#match? @type.enum.variant "^[A-Z]"))

; The same inside a macro, where the tree has only words.
((token_tree
  (identifier) @_enum
  .
  "::"
  .
  (identifier) @type.enum.variant)
  (#match? @_enum "^[A-Z]")
  (#match? @type.enum.variant "^[A-Z]"))

((token_tree
  (identifier) @type
  .
  "::")
  (#match? @type "^[A-Z]"))

; `Kind::Big { size: 1 }`, as a value and as a pattern.
((struct_expression
  name: (scoped_type_identifier
    path: [
      (identifier) @_enum
      (scoped_identifier
        name: (identifier) @_enum)
    ]
    name: (type_identifier) @type.enum.variant))
  (#match? @_enum "^[A-Z]"))

((struct_pattern
  type: (scoped_type_identifier
    path: [
      (identifier) @_enum
      (scoped_identifier
        name: (identifier) @_enum)
    ]
    name: (type_identifier) @type.enum.variant))
  (#match? @_enum "^[A-Z]"))

; The grammar's pattern for constants never matches: it ends in `$'`.
((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]+$"))

; What comes before another `::` is a type: `Outer::Inner::new()`.
((scoped_identifier
  path: [
    (identifier) @type
    (scoped_identifier
      name: (identifier) @type)
  ])
  (#match? @type "^[A-Z]"))

(enum_variant
  name: (identifier) @type.enum.variant)

((identifier) @type.enum.variant
  (#any-of? @type.enum.variant "Some" "None" "Ok" "Err"))

; `derive` and the traits it names.
((attribute
  (identifier) @attribute.derive)
  (#eq? @attribute.derive "derive"))

((attribute
  (identifier) @_derive
  arguments: (token_tree
    (identifier) @constructor))
  (#eq? @_derive "derive")
  (#match? @constructor "^[A-Z]"))
