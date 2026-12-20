;; Extensión de ejemplo para Forja: pasa a mayúsculas las letras sin tilde de la selección.
;; Está en WAT, el texto de WebAssembly; mayusculas.wasm es lo mismo compilado (lo regenera `cargo test -p forja`).
;; Una extensión de verdad se suele escribir en Rust, C, Go… y se compila a .wasm.
(module
  (import "forja" "selection" (func $selection (param i32 i32) (result i32)))
  (import "forja" "set_selection" (func $set_selection (param i32 i32)))
  (import "forja" "notify" (func $notify (param i32 i32)))
  (memory (export "memory") 2)
  (data (i32.const 0) "Selecci\c3\b3n en may\c3\basculas")
  (func (export "run")
    (local $n i32) (local $i i32) (local $c i32)
    ;; La selección va a partir del byte 1024; si no cabe entera, se cambia lo que cabe.
    (local.set $n (call $selection (i32.const 1024) (i32.const 64512)))
    (if (i32.gt_s (local.get $n) (i32.const 64512)) (then (local.set $n (i32.const 64512))))
    (block $fin
      (loop $siguiente
        (br_if $fin (i32.ge_s (local.get $i) (local.get $n)))
        (local.set $c (i32.load8_u (i32.add (i32.const 1024) (local.get $i))))
        (if (i32.and (i32.ge_u (local.get $c) (i32.const 97)) (i32.le_u (local.get $c) (i32.const 122)))
          (then (i32.store8 (i32.add (i32.const 1024) (local.get $i)) (i32.sub (local.get $c) (i32.const 32)))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $siguiente)))
    (call $set_selection (i32.const 1024) (local.get $n))
    (call $notify (i32.const 0) (i32.const 25))))
