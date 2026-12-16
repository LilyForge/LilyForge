;;;; Embedded verbatim by `xtask/src/command/gen_builtins.rs`'s `PROBE_SCRIPT`, inside a throwaway
;;;; `.ly` file's toplevel `#(begin ...)` block, compiled once per target installation. See that
;;;; module's own rustdoc for why this lives here rather than being reimplemented in Rust.
;;;;
;;;; Every binding this script reads (`all-grob-descriptions`, `$defaultlayout`, `drumPitchNames`,
;;;; `language-pitch-names`, and the rest) is evaluated LilyPond state, reachable only because the
;;;; standard initialisation files have already run by the time this block executes — never this
;;;; crate's own parser reading a `.ly`/`.scm` file's syntax.

;; A minimal, dependency-free suffix check: `(ice-9 regex)`'s `ly:make-regex` is LilyPond's own
;; addition and portable across the Guile versions this ecosystem supports, but a plain string
;; comparison needs nothing at all.
(define (lilyforge-ends-with? s suffix)
  (let ((ls (string-length s)) (lx (string-length suffix)))
    (and (>= ls lx) (string=? (substring s (- ls lx)) suffix))))

;; Guile 2.2 (the Guile every LilyPond up to 2.24.x embeds) has `procedure-documentation` prepend
;; the formal argument list as a literal `"(args...)\n"` header before the actual prose; Guile 3.0
;; (2.25.x/2.26.x onward) does not. Stripping that header here, once, is what lets the very same
;; probe script mean the same thing by "documentation" on either version — this crate's own
;; `BuiltinData` schema has exactly one `description` field per command, not a per-version quirk
;; every consumer would otherwise have to know about.
(define (lilyforge-strip-doc-arglist-header doc)
  (if (and (> (string-length doc) 0) (char=? (string-ref doc 0) #\())
      (let ((close (string-index doc #\))))
        (if close
            (let loop ((i (+ close 1)))
              (if (and (< i (string-length doc)) (char=? (string-ref doc i) #\newline))
                  (loop (+ i 1))
                  (substring doc i)))
            doc))
      doc))

;; `val`'s own docstring (`procedure-documentation`), normalised to the empty string when `val`
;; carries none — the same "empty means undocumented" convention `backend-doc`/grob-property
;; `description` fields already use, so callers never need a separate `#f`-vs-`""` branch.
(define (lilyforge-doc-string val)
  (let ((doc (procedure-documentation val)))
    (if (string? doc) (lilyforge-strip-doc-arglist-header doc) "")))

;; A heap address is a fact about one run's memory, never about the release being described.
;; Guile prints an opaque object as `#<Type ADDRESS>` (`#<<Font-tree-node> 11388b5a0>`, the
;; `fonts` variable of every `\paper` block), and the address differs between two runs of the same
;; LilyPond on the same input — which would silently defeat the "idempotent and diffable"
;; requirement the moment a section extracted such a value. These three helpers remove the address
;; and nothing else: `#<<Font-tree-node> 11388b5a0>` becomes `#<<Font-tree-node>>`, while
;; `#<Mom 3/16>` — a printed form that carries real, stable content — is left exactly as it is.
(define (lilyforge-hex-char? c)
  (or (char-numeric? c)
      (memv (char-downcase c) '(#\a #\b #\c #\d #\e #\f))))

(define (lilyforge-all-hex? text)
  (let loop ((i 0))
    (or (>= i (string-length text))
        (and (lilyforge-hex-char? (string-ref text i)) (loop (+ i 1))))))

;; `#f` unless `token` is a bare heap address (six or more hex digits, optionally `0x`-prefixed,
;; followed only by closing angle brackets), in which case those closing brackets — the part that
;; still belongs to the printed form — are returned. Six digits is the threshold because a shorter
;; hex-looking run is far more likely to be real content than an address; this is a narrow,
;; deliberate heuristic, and the alternative to having one is non-deterministic output.
(define (lilyforge-address-tail token)
  (let* ((len (string-length token))
         (end (let loop ((i len))
                (if (and (> i 0) (char=? (string-ref token (- i 1)) #\>)) (loop (- i 1)) i)))
         (start (if (and (>= end 2) (string=? (substring token 0 2) "0x")) 2 0))
         (body (if (<= start end) (substring token start end) "")))
    (and (>= (string-length body) 6)
         (lilyforge-all-hex? body)
         (substring token end len))))

(define (lilyforge-strip-heap-addresses text)
  (let loop ((tokens (string-split text #\space)) (out "") (first #t))
    (if (null? tokens)
        out
        (let ((tail (lilyforge-address-tail (car tokens))))
          (cond
            (tail (loop (cdr tokens) (string-append out tail) first))
            (first (loop (cdr tokens) (car tokens) #f))
            (else (loop (cdr tokens) (string-append out " " (car tokens)) #f)))))))

;; Normalises any Scheme value into the narrow, tagged shape `xtask/src/sexpr.rs` reads back —
;; never a procedure or closure, per the hard rule: a callback is recorded by name (`cb`), never
;; as executable data.
;;
;; A grob property's default is sometimes an `ly:make-unpure-pure-container` wrapping two
;; procedures rather than a bare procedure, which is exactly as much executable-code-as-data as a
;; bare callback and gets the same treatment. It matters beyond the "never embed executable data"
;; rule, too: `write`-ing one directly prints an embedded anonymous procedure's *memory address*
;; (`#<procedure 10b271b80 at ...>`), which differs between two runs of the same LilyPond on the
;; same input and would silently defeat the "idempotent and diffable" requirement.
(define (lilyforge-tag v)
  (cond
    ((boolean? v) (list 'bool v))
    ((number? v) (list 'num (number->string v)))
    ((string? v) (list 'str v))
    ((symbol? v) (list 'sym v))
    ((procedure? v)
     (let ((n (procedure-name v)))
       (list 'cb (if n (symbol->string n) "anonymous"))))
    ((ly:unpure-pure-container? v) (list 'cb "unpure-pure-container"))
    ((null? v) (list 'list))
    ((pair? v)
     (if (list? v)
         (cons 'list (map lilyforge-tag v))
         (list 'pair (lilyforge-tag (car v)) (lilyforge-tag (cdr v)))))
    (else (list 'other
                (lilyforge-strip-heap-addresses
                  (call-with-output-string (lambda (port) (write v port))))))))

;; Runs `thunk`, catching any Guile error into a `(lilyforge-error key args)` value instead of
;; letting one missing variable abort every later section — the "fails loudly and specifically,
;; naming what was expected" requirement, applied per extraction section.
(define (lilyforge-safe thunk)
  (catch #t
    thunk
    (lambda (key . args)
      (list 'lilyforge-error
            (symbol->string key)
            (call-with-output-string (lambda (port) (write args port)))))))

;; ---- grobs: scm/lily/define-grobs.scm's `all-grob-descriptions` ----

(define (lilyforge-grob-entry pair)
  (let* ((name (car pair))
         (alist (cdr pair))
         (meta (or (assoc-get 'meta alist) '()))
         (class (assoc-get 'class meta #f))
         (interfaces (or (assoc-get 'interfaces meta) '()))
         (description (assoc-get 'description meta ""))
         (props (filter (lambda (kv) (not (eq? (car kv) 'meta))) alist)))
    (list (symbol->string name)
          (if (symbol? class) (symbol->string class) "Unknown")
          (map symbol->string interfaces)
          (if (string? description) description "")
          (map (lambda (kv)
                 (list (symbol->string (car kv)) (lilyforge-tag (cdr kv))))
               props))))

(define lilyforge-grobs
  (lilyforge-safe (lambda () (map lilyforge-grob-entry all-grob-descriptions))))

;; ---- grob properties: scm/lily/define-grob-properties.scm's `all-user-grob-properties` ----

(define (lilyforge-grob-property-entry sym)
  (let* ((pred (object-property sym 'backend-type?))
         (doc (object-property sym 'backend-doc))
         (pred-name (if (and pred (procedure? pred) (procedure-name pred))
                        (symbol->string (procedure-name pred))
                        "unknown")))
    (list (symbol->string sym) pred-name (if (string? doc) doc ""))))

(define lilyforge-grob-properties
  (lilyforge-safe
    (lambda () (map lilyforge-grob-property-entry all-user-grob-properties))))

;; ---- interfaces: scm/lily/define-grob-interfaces.scm's `ly:add-interface`, read back via the
;;      evaluated `ly:all-grob-interfaces` hash table, never by parsing the source file ----

(define lilyforge-interfaces
  (lilyforge-safe
    (lambda ()
      (hash-fold
        (lambda (key val acc)
          (let ((doc (cadr val)) (props (caddr val)))
            (cons (list (symbol->string key)
                        (if (string? doc) doc "")
                        (map symbol->string props))
                  acc)))
        '()
        (ly:all-grob-interfaces)))))

;; ---- contexts: the evaluated `\layout` context definitions, via `ly:output-description`,
;;      never by parsing `ly/engraver-init.ly`'s own `.ly` syntax ----

(define (lilyforge-context-entry pair)
  (let* ((desc (cdr pair))
         (name (assoc-get 'context-name desc))
         (aliases (or (assoc-get 'aliases desc) '()))
         (description (assoc-get 'description desc ""))
         (accepts (or (assoc-get 'accepts desc) '()))
         (default-child (assoc-get 'default-child desc #f)))
    (list (symbol->string name)
          (map symbol->string aliases)
          (if (string? description) description "")
          (map symbol->string accepts)
          (if (symbol? default-child) (symbol->string default-child) #f))))

(define lilyforge-contexts
  (lilyforge-safe
    (lambda ()
      (map lilyforge-context-entry (ly:output-description $defaultlayout)))))

;; ---- context properties: scm/lily/define-context-properties.scm's
;;      `all-user-translation-properties` ----
;;
;; Read through the very same Guile object properties the grob-property section above reads, one
;; namespace over (`translation-type?`/`translation-doc` rather than `backend-type?`/`backend-doc`),
;; never by parsing the source file's own Scheme syntax.

(define (lilyforge-context-property-entry sym)
  (let* ((pred (object-property sym 'translation-type?))
         (doc (object-property sym 'translation-doc))
         (pred-name (if (and pred (procedure? pred) (procedure-name pred))
                        (symbol->string (procedure-name pred))
                        "unknown")))
    (list (symbol->string sym) pred-name (if (string? doc) doc ""))))

(define lilyforge-context-properties
  (lilyforge-safe
    (lambda () (map lilyforge-context-property-entry all-user-translation-properties))))

;; ---- translators: every `ly:get-all-translators` entry, described by
;;      `ly:translator-description` ----
;;
;; The engraver/performer split is read off the translator's **name suffix**, which sounds like a
;; guess and is not: on 2.26.0 the 163 translators divide exactly into 145 `_engraver`, 16
;; `_performer` and 2 that are neither (`Timing_translator`, `Mark_tracking_translator`) — and
;; those last two are genuinely neither, which is what `"unknown"` records rather than a failure to
;; classify them.
;;
;; The tempting alternative — deriving the kind from which default output definition's contexts
;; `consists` the translator — was tried and is **wrong**: an engraver nobody consists by default
;; (`Ambitus_engraver`, `Horizontal_bracket_engraver`, and every other opt-in engraver a user adds
;; with `\consists`) is reachable from neither default definition and would be misclassified. The
;; default `consists` lists are extracted too, in their own section below, where they answer the
;; question they can actually answer.

(define (lilyforge-translator-entry t)
  (let* ((name (ly:translator-name t))
         (text (symbol->string name))
         (desc (ly:translator-description t))
         (doc (assoc-get 'description desc ""))
         (syms (lambda (key) (map symbol->string (or (assoc-get key desc) '())))))
    (list text
          (cond ((lilyforge-ends-with? text "_engraver") "engraver")
                ((lilyforge-ends-with? text "_performer") "performer")
                (else "unknown"))
          (if (string? doc) doc "")
          (syms 'grobs-created)
          (syms 'properties-read)
          (syms 'properties-written)
          (syms 'events-accepted))))

(define lilyforge-translators
  (lilyforge-safe
    (lambda () (map lilyforge-translator-entry (ly:get-all-translators)))))

;; ---- default `consists` lists: which translators each context consists out of the box, per
;;      output definition ----

(define (lilyforge-context-consists-entry name descs)
  (let ((get (lambda (d)
               (let ((ctx (assoc-get name d)))
                 (if ctx (map symbol->string (or (assoc-get 'consists ctx) '())) '())))))
    (list (symbol->string name) (get (car descs)) (get (cdr descs)))))

;; The union of the two output definitions' context names, so that a context defined for only one
;; of them still gets an entry — with an empty list for the definition it is absent from, never a
;; missing entry a caller would have to distinguish from "consists nothing".
(define lilyforge-context-consists
  (lilyforge-safe
    (lambda ()
      (let* ((layout (ly:output-description $defaultlayout))
             (midi (ly:output-description $defaultmidi))
             (names (delete-duplicates (append (map car layout) (map car midi)))))
        (map (lambda (name) (lilyforge-context-consists-entry name (cons layout midi)))
             (sort names (lambda (a b) (string<? (symbol->string a) (symbol->string b)))))))))

;; ---- markup commands: every non-internal `markup-function?`/`markup-list-function?` binding in
;;      `(lily)`/`(lily accreg)`, the same accessors scm/lily/document-markup.scm itself uses to
;;      generate the Notation Reference's own listing ----

;; `markup-function-internal?` does not exist on every supported release (absent on 2.24.4, added
;; later) — resolved once via `module-variable` rather than assumed, so an older installation still
;; extracts every markup command instead of failing this whole section on an unbound variable.
(define lilyforge-markup-internal?
  (let ((var (module-variable (current-module) 'markup-function-internal?)))
    (if var (variable-ref var) (lambda (x) #f))))

;; `module-for-each`'s own iteration order is a hash-table order, and there is no guarantee it is
;; the same between two separate process runs (a hash keyed on symbol identity can depend on where
;; the reader happened to intern each one). The design requires this generator's output to be byte-
;; identical across runs, so the "first `-markup`/`-markup-list` binding wins when a name collides
;; across variants" rule below is applied to candidates **sorted by their full binding name**
;; first, rather than to whatever order `module-for-each` happens to visit them in.
(define (lilyforge-collect-markup-candidates)
  (let ((candidates '()))
    (for-each
      (lambda (m)
        (module-for-each
          (lambda (name var) (set! candidates (cons (cons name var) candidates)))
          (module-public-interface m)))
      (cons (current-module) (map resolve-module '((lily) (lily accreg)))))
    (sort candidates (lambda (a b) (string<? (symbol->string (car a)) (symbol->string (car b)))))))

(define lilyforge-markup-commands
  (lilyforge-safe
    (lambda ()
      (let ((seen (make-hash-table 61))
            (found '()))
        (for-each
          (lambda (candidate)
            (let* ((name (car candidate))
                   (var (cdr candidate))
                   (str-name (symbol->string name))
                   (base (cond
                           ((lilyforge-ends-with? str-name "-markup-list")
                            (substring str-name 0 (- (string-length str-name) 12)))
                           ((lilyforge-ends-with? str-name "-markup")
                            (substring str-name 0 (- (string-length str-name) 7)))
                           (else #f)))
                   (val (variable-ref var)))
              (if (and base (not (hash-ref seen base #f)))
                  (let ((is-markup (and (markup-function? val)
                                         (not (lilyforge-markup-internal? val))))
                        (is-markup-list (and (markup-list-function? val)
                                              (not (lilyforge-markup-internal? val)))))
                    (if (or is-markup is-markup-list)
                        (begin
                          (hash-set! seen base #t)
                          (let* ((sig (markup-command-signature val))
                                 (cat (markup-function-category val))
                                 (cat-str
                                   (cond
                                     ((null? cat) "")
                                     ((symbol? cat) (symbol->string cat))
                                     ((pair? cat) (string-join (map symbol->string cat) "+"))
                                     (else "")))
                                 (pred-names
                                   (map (lambda (p)
                                          (if (and (procedure? p) (procedure-name p))
                                              (symbol->string (procedure-name p))
                                              "unknown"))
                                        sig))
                                 (doc (lilyforge-doc-string val)))
                            (set! found
                                  (cons (list base (length sig) cat-str pred-names doc)
                                        found)))))))))
          (lilyforge-collect-markup-candidates))
        found))))

;; ---- music functions: every `ly:music-function?` binding reachable once
;;      ly/music-functions-init.ly and its companions have loaded, the same accessor
;;      scm/lily/document-identifiers.scm uses for its own listing ----

(define lilyforge-music-functions
  (lilyforge-safe
    (lambda ()
      (filter-map
        (lambda (pair)
          (let ((name (car pair)) (val (cdr pair)))
            (and (ly:music-function? val)
                 (let* ((sig (ly:music-function-signature val))
                        (arg-sigs (cdr sig))
                        (pred-names
                          (map (lambda (p)
                                 (let ((pred (if (pair? p) (car p) p)))
                                   (if (and (procedure? pred) (procedure-name pred))
                                       (symbol->string (procedure-name pred))
                                       "unknown")))
                               arg-sigs))
                        ;; `val` (the `ly:music-function?` wrapper) carries no docstring itself —
                        ;; `ly:music-function-extract` is the same accessor
                        ;; `scm/lily/document-identifiers.scm` uses to reach the inner procedure
                        ;; `define-music-function` actually attached one to.
                        (doc (lilyforge-doc-string (ly:music-function-extract val))))
                   (list (symbol->string name) (length arg-sigs) pred-names doc)))))
        (ly:module->alist (current-module))))))

;; ---- predefined music events: every top-level binding that is a real `ly:music?` object but
;;      *not* a `ly:music-function?` (`\sustainOn`, `\unaCorda`, `\break`'s zero-arg siblings, and
;;      the rest of `ly/*.ly`'s predefined event/spanner identifiers) — a category
;;      `lilyforge-music-functions` above never sees at all, since these are plain variables, not
;;      functions to call. Conformance fix: this was the missing table that made
;;      `unresolved_reference_diagnostic` (`crates/lilyparse/src/diagnostics/convert.rs`) flag
;;      `\sustainOn`/`\sustainOff` as an undefined reference — real, valid LilyPond, just never
;;      captured by either existing table. No `procedure-documentation` exists for a bare `Music`
;;      object (only a procedure carries one), so the one fact genuinely available by
;;      introspection is the underlying event's own `'name` property (`SustainEvent`, and so on) —
;;      an honest, automatically-derived fragment rather than invented prose. ----

(define lilyforge-predefined-music-events
  (lilyforge-safe
    (lambda ()
      (filter-map
        (lambda (pair)
          (let ((name (car pair)) (val (cdr pair)))
            (and (ly:music? val)
                 (not (ly:music-function? val))
                 (let ((event-name (ly:music-property val 'name)))
                   (list (symbol->string name)
                         (if (symbol? event-name) (symbol->string event-name) ""))))))
        (ly:module->alist (current-module))))))

;; ---- note-name tables: scm/lily/define-note-names.scm's `language-pitch-names` ----

(define (lilyforge-pitch-word-entry word-entry)
  (let* ((word (car word-entry))
         (pitch (cdr word-entry)))
    (list (symbol->string word)
          (number->string (ly:pitch-octave pitch))
          (number->string (ly:pitch-notename pitch))
          (number->string (ly:pitch-alteration pitch)))))

(define lilyforge-pitch-names
  (lilyforge-safe
    (lambda ()
      (map (lambda (lang-entry)
             (list (symbol->string (car lang-entry))
                   (map lilyforge-pitch-word-entry (cdr lang-entry))))
           language-pitch-names))))

;; ---- drum-name table: ly/drumpitch-init.ly's `drumPitchNames` ----

(define lilyforge-drum-names
  (lilyforge-safe
    (lambda ()
      (map (lambda (pair) (list (symbol->string (car pair)) (symbol->string (cdr pair))))
           drumPitchNames))))

;; ---- output-definition variables: what `\paper`, `\layout` and `\midi` blocks define ----
;;
;; Read from each default output definition's own scope, never from a list of variable names
;; transcribed out of the Notation Reference.
;;
;; A context definition is **not** a variable and is excluded: of `$defaultlayout`'s 50 entries 43
;; are context definitions and 7 are variables, of `$defaultmidi`'s 37 entries 36 are context
;; definitions and 1 is a variable, and a caller asking "what can I write in a `\layout` block" is
;; already served for contexts by the `contexts` and `context-consists` sections. The exclusion also protects the idempotence — a context
;; definition has no printable form beyond its heap address.
;;
;; The honest shape of the result, recorded here so a later reader is not surprised by it: the
;; `\paper` scope is where the variables actually live (92 on 2.26.0), while the `\layout` and
;; `\midi` scopes define almost nothing of their own beyond the dimension constants (`mm`, `cm`,
;; `in`, `bp`, `pt`). Which `\paper` variables a `\layout` block honours is documented prose in the
;; Notation Reference, not evaluated state, and is therefore not extracted here.

(define (lilyforge-output-def-variables od)
  (filter-map
    (lambda (entry)
      (let ((name (car entry)) (val (cdr entry)))
        (and (not (ly:context-def? val))
             (list (symbol->string name) (lilyforge-tag val)))))
    (ly:module->alist (ly:output-def-scope od))))

(define lilyforge-output-def-variables-all
  (lilyforge-safe
    (lambda ()
      (list (list "paper" (lilyforge-output-def-variables $defaultpaper))
            (list "layout" (lilyforge-output-def-variables $defaultlayout))
            (list "midi" (lilyforge-output-def-variables $defaultmidi))))))

;; ---- header fields: the `header:` properties LilyPond's own default titling reads ----
;;
;; The design records that `\header` is not introspectable, on the grounds that LilyPond accepts any
;; identifier in a `\header` block and the conventional set exists only in the Notation Reference.
;; The first half is true and the second is not, quite: the default `\paper`'s own titling markups
;; — `bookTitleMarkup`, `scoreTitleMarkup`, the header and footer markups — read their fields
;; through `\fromproperty #'header:title` and its siblings, so the set of fields that release's
;; default titling actually consumes is reachable by walking those markup expressions for symbols
;; named `header:…`. That is an extraction, and it is what this section does.
;;
;; Every `\paper` variable is walked rather than a fixed list of six markup names, so a release
;; that adds a titling markup contributes its fields without a probe change. A procedure is never
;; descended into: a field a callback computes at typeset time is not reachable by inspecting a
;; value, and inventing one would be exactly the transcription this section exists to avoid.
;;
;; What this does **not** claim: that these are the only fields LilyPond accepts. They are the
;; fields its own default titling reads — which is the set a completion list should offer, and a
;; traceable fact about the release rather than a copy of a manual.

(define (lilyforge-collect-header-fields v acc)
  (cond
    ((symbol? v)
     (let ((text (symbol->string v)))
       (if (string-prefix? "header:" text) (cons (substring text 7) acc) acc)))
    ((pair? v) (lilyforge-collect-header-fields
                 (car v)
                 (lilyforge-collect-header-fields (cdr v) acc)))
    (else acc)))

(define lilyforge-header-fields
  (lilyforge-safe
    (lambda ()
      (delete-duplicates
        (fold (lambda (entry acc)
                (lilyforge-collect-header-fields (cdr entry) acc))
              '()
              (ly:module->alist (ly:output-def-scope $defaultpaper)))))))

;; ---- clefs: scm/lily/parser-clef.scm's `supported-clefs` ----
;;
;; The list holds bare `newline` symbols as layout separators for its own error message; only the
;; pairs are clef definitions, and only their names are wanted here. 79 on 2.26.0, 73 on 2.24.4 —
;; the "102" is the length of the whole list, separators included, not the number of clefs.

(define lilyforge-clefs
  (lilyforge-safe
    (lambda () (map car (filter pair? supported-clefs)))))

;; ---- MIDI instrument names: scm/lily/midi.scm's `instrument-names-alist` ----

(define lilyforge-midi-instruments
  (lilyforge-safe
    (lambda () (map car instrument-names-alist))))

;; ---- music glyph names: the loaded Emmentaler font's own glyph list ----
;;
;; `ly:otf-glyph-list` reads the font file this installation actually ships, which is what makes
;; the count differ between releases (664 on 2.26.0, 632 on 2.24.4) rather than being one list
;; repeated.

(define lilyforge-music-glyphs
  (lilyforge-safe
    (lambda () (ly:otf-glyph-list (ly:system-font-load "emmentaler-20")))))

;; ---- accidental styles: scm/lily/music-functions.scm's `accidental-styles` ----
;;
;; The design lists this among the vocabularies "defined in LilyPond's parser and Scheme sources without
;; an introspectable registry", to be curated if at all. There is a registry: `accidental-styles`
;; is a `define-session-public` alist on both supported releases, and it is the very alist
;; `set-accidental-style` looks the user's argument up in. Extracted, therefore, not transcribed.

(define lilyforge-accidental-styles
  (lilyforge-safe
    (lambda () (map (lambda (entry) (symbol->string (car entry))) accidental-styles))))

;; ---- key modes: ly/scale-definitions-init.ly's scale definitions ----
;;
;; Also listed by the design as un-introspectable, and also introspectable: `\key`'s second argument is
;; declared `number-pair-list?` (`ly/music-functions-init.ly`), and the modes are exactly the
;; top-level bindings that satisfy it — `major`, `minor` and the seven church modes on both
;; supported releases. The predicate is LilyPond's own admission test for the argument, not a
;; shape this probe invented: a binding it accepts is a binding `\key` accepts.

(define lilyforge-key-modes
  (lilyforge-safe
    (lambda ()
      (filter-map
        (lambda (entry)
          (let ((val (cdr entry)))
            (and (pair? val)
                 (number-pair-list? val)
                 (symbol->string (car entry)))))
        (ly:module->alist (current-module))))))

;; ---- repeat types: the one transcription, verified here against this installation ----
;;
;; `\repeat`'s type words are the keys of an alist written inline inside `make-repeat`
;; (scm/lily/music-functions.scm), bound to no name a probe can read. The design permits a curated list
;; in exactly this situation, and requires it to be testable. The words are not written here: the
;; generator passes them in `LILYFORGE_GEN_BUILTINS_REPEAT_TYPES`, so the list and its citation
;; live in one place (`xtask/src/command/gen_builtins.rs`) rather than two, and this section
;; answers what the installation does with each of them.
;;
;; The answer is the music type `make-repeat` builds for the word. An unknown word makes it warn
;; and fall back to `VoltaRepeatedMusic`, so a word other than `volta` that comes back as
;; `VoltaRepeatedMusic` was rejected by this release — which is the generator's check, made on
;; evidence from the installation rather than on the transcriber's confidence.

(define lilyforge-repeat-types
  (lilyforge-safe
    (lambda ()
      (let* ((raw (getenv "LILYFORGE_GEN_BUILTINS_REPEAT_TYPES"))
             (words (if (string? raw)
                        (filter (lambda (word) (> (string-length word) 0))
                                (string-split raw #\space))
                        '())))
        (map (lambda (word)
               (let ((name (ly:music-property
                             (make-repeat word
                                          2
                                          (make-music 'SequentialMusic 'elements '())
                                          '())
                             'name)))
                 (list word (if (symbol? name) (symbol->string name) ""))))
             words)))))

;; ---- Scheme procedures: LilyPond's own `ly:` primitives ----
;;
;; What a user writes inside `#( … )` is Scheme, and only part of that vocabulary is a fact about
;; the release. The part that is, is the `ly:` namespace: LilyPond's own marker for the procedures
;; it defines and supports, exactly the kind of convention the `_engraver` suffix already is. 786
;; of them on 2.26.0, 470 carrying a docstring.
;;
;; Not extracted, deliberately: Guile's own 1255 core procedures, which belong to the language
;; rather than to the release and would be the same list for every LilyPond built against that
;; Guile; and the 1148 non-`ly:` procedures in the same module, which have no introspectable marker
;; separating LilyPond's supported Scheme helpers from its internal ones — the module holds every
;; Scheme-defined engraver too, since an engraver is a procedure.

(define (lilyforge-scheme-procedure-entry text val)
  (let* ((arity (procedure-minimum-arity val))
         (required (if (pair? arity) (car arity) 0))
         (optional (if (pair? arity) (cadr arity) 0))
         (rest (if (pair? arity) (caddr arity) #f)))
    (list text
          (number->string required)
          (number->string optional)
          (if rest "#t" "#f")
          (lilyforge-doc-string val))))

(define lilyforge-scheme-procedures
  (lilyforge-safe
    (lambda ()
      (let ((found '()))
        (module-for-each
          (lambda (name var)
            (let ((text (symbol->string name)))
              (if (and (string-prefix? "ly:" text)
                       (variable-bound? var)
                       (procedure? (variable-ref var)))
                  (set! found
                        (cons (lilyforge-scheme-procedure-entry text (variable-ref var))
                              found)))))
          (module-public-interface (resolve-module '(lily))))
        found))))

;; ---- write everything to the path the generator named ----

;; Every section is `(name <value>)` — a two-element list, never a spliced `cons` — so that a
;; successful extraction (`<value>` = the list of records) and a caught failure (`<value>` =
;; `(lilyforge-error key args)`, itself a list) have exactly the same shape from the reader's
;; point of view: one nested list to unwrap, whichever it turns out to hold.
;; ---- paper variable descriptions: scm/lily/define-paper-variables.scm's
;;      `all-paper-variable-descriptions` ----
;;
;; The initialisation files do not load it; LilyPond's own documentation generator does, with the
;; same `ly:load`. A release without the file (2.24.x) documents these variables only in its
;; manual, so its table is empty rather than borrowed from another release.

(define lilyforge-paper-variable-docs
  (lilyforge-safe
    (lambda ()
      (if (%search-load-path "lily/define-paper-variables.scm")
          (begin
            (ly:load "define-paper-variables")
            (map
              (lambda (entry)
                (list (symbol->string (car entry))
                      (symbol->string (procedure-name (cadr entry)))
                      (caddr entry)))
              all-paper-variable-descriptions))
          '()))))

(let ((out-path (getenv "LILYFORGE_GEN_BUILTINS_OUT")))
  (if out-path
      (call-with-output-file out-path
        (lambda (port)
          ;; `LC_ALL=C` would otherwise have `write` escape every non-ASCII character.
          (set-port-encoding! port "UTF-8")
          (write
            (list 'builtins
                  (list 'grobs lilyforge-grobs)
                  (list 'grob-properties lilyforge-grob-properties)
                  (list 'interfaces lilyforge-interfaces)
                  (list 'contexts lilyforge-contexts)
                  (list 'context-properties lilyforge-context-properties)
                  (list 'translators lilyforge-translators)
                  (list 'context-consists lilyforge-context-consists)
                  (list 'markup-commands lilyforge-markup-commands)
                  (list 'music-functions lilyforge-music-functions)
                  (list 'predefined-music-events lilyforge-predefined-music-events)
                  (list 'pitch-names lilyforge-pitch-names)
                  (list 'drum-names lilyforge-drum-names)
                  (list 'output-def-variables lilyforge-output-def-variables-all)
                  (list 'header-fields lilyforge-header-fields)
                  (list 'clefs lilyforge-clefs)
                  (list 'midi-instruments lilyforge-midi-instruments)
                  (list 'music-glyphs lilyforge-music-glyphs)
                  (list 'accidental-styles lilyforge-accidental-styles)
                  (list 'key-modes lilyforge-key-modes)
                  (list 'repeat-types lilyforge-repeat-types)
                  (list 'scheme-procedures lilyforge-scheme-procedures)
                  (list 'paper-variable-docs lilyforge-paper-variable-docs))
            port))))
  (display "LILYFORGE-GEN-BUILTINS-DONE") (newline))
