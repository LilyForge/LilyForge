% This file is copied verbatim into every generated `crates/groblens/probe/lilyforge-*.ly`,
% ahead of the per-version, per-grob-type override block `gen_probe.rs` appends. See
% `crates/groblens/probe/PROVENANCE.md` and `docs/GROBLENS-PROBE.md` for how each finding below
% was measured, and `docs/adr/0006-scheme-probe.md` for the invariant every line here is written
% against: an instrumented build must produce byte-identical non-SVG output to an uninstrumented
% one. Verified directly, repeatedly, against real LilyPond output while writing this file.

% The manifest path is passed by the Rust injector via an environment variable rather than a
% fixed name, so concurrent builds in different output directories never collide. Opening it is
% wrapped in catch: per ADR-0006's survivability requirement, a probe that cannot write its
% manifest must not fail the build -- it falls back to a discarded string port, so every
% subsequent write in this file still has somewhere harmless to go, and lilybuild's own artifact
% confirmation (never globbing blindly) reports the missing manifest as absent, not as a build
% failure.
#(define lilyforge-manifest-port
   (let ((path (getenv "LILYFORGE_MANIFEST_PATH")))
     (if (not path)
         (open-output-string)
         (catch #t
           (lambda () (open-output-file path))
           (lambda (key . args) (open-output-string))))))

% Bumped whenever this file's record shape or field semantics change; recorded in
% crates/groblens/probe/PROVENANCE.md alongside which installation last regenerated each file.
% "2" (docs/GROBLENS-PROBE.md §9): the header gains `staff-space-points`, and every
% grob record gains `x-parent`/`y-parent` partial-identity keys.
#(define lilyforge-probe-version "2")

% Guile's own `current-time`, named through its module. The score's Scheme shares this module, and
% both headers are written long after the score has loaded its libraries: `(srfi srfi-19)` rebinds
% the plain name to a procedure returning a time object, which `gmtime` refuses, failing the whole
% build.
#(define (lilyforge-epoch-seconds) ((@ (guile) current-time)))

% The header **must not** be written eagerly at file-load time, unlike format-version 1's header.
% Measured directly (docs/GROBLENS-PROBE.md §9): `-dinclude-settings` content runs before the main
% file's own top-level forms, including any `\paper { #(set-global-staff-size N) }` the score
% itself contains -- a header written here, at load time, would silently and permanently report
% the *default* staff size regardless of what the actual score requests, confirmed by a real
% instrumented compile of a 12pt-staff-size fixture reporting 5.0 (the default) instead of 3.0.
% The header is instead written lazily, the first time any grob is probed -- by then every
% `\paper`-block setting in the whole file has already taken effect, and it is still, structurally,
% the first line ever written to the port, satisfying `ManifestReader::new`'s "header is line one"
% contract exactly as format-version 1 already did.
#(define lilyforge-header-written? #f)
#(define (lilyforge-write-header-if-needed! grob)
   (if (not lilyforge-header-written?)
       (let* ((layout (ly:grob-layout grob))
              ;; `staff-space` and `pt` are both plain `ly:output-def-lookup` reads on the grob's
              ;; own output-def -- a structural accessor, not a grob-property read, and outside
              ;; the class of calls the tier-1 narrowings (docs/GROBLENS-PROBE.md §4) found
              ;; unsafe. Verified directly: an instrumented compile calling exactly this pair of
              ;; lookups (plus `ly:grob-parent`, see `lilyforge-parent-partial-key` below) produced
              ;; byte-identical PostScript output to an uninstrumented compile on LilyPond 2.26.0,
              ;; on a fixture covering notes, a slur, and text -- docs/GROBLENS-PROBE.md §9 records
              ;; the measurement. `scm/lily/paper.scm`'s `layout-set-absolute-staff-size-in-module`
              ;; is what sets both bindings; their ratio is staff-space in points directly --
              ;; verified against real output: 5.0 at the default 20pt global staff size, 3.0 at a
              ;; `#(set-global-staff-size 12)` fixture, 4.0 at 16 -- confirming
              ;; the analysis's independently measured 5pt-at-
              ;; default finding and its generalisation to a non-default size.
              (staff-space (ly:output-def-lookup layout 'staff-space))
              (pt (ly:output-def-lookup layout 'pt)))
         (set! lilyforge-header-written? #t)
         (write (list 'header (cons 'format-version 2) (cons 'lilypond-version (lilypond-version))
                      (cons 'probe-version lilyforge-probe-version)
                      (cons 'generated-at (strftime "%Y-%m-%dT%H:%M:%SZ" (gmtime (lilyforge-epoch-seconds))))
                      (cons 'staff-space-points (exact->inexact (/ staff-space pt))))
                lilyforge-manifest-port)
         (newline lilyforge-manifest-port))))

% -----------------------------------------------------------------------------------------------
% `grobtrace`'s trace extension. Additive and independently failable: everything
% below writes to its OWN port (`lilyforge-trace-port`), gated by its OWN pair of environment
% variables (`LILYFORGE_TRACE_FILTER_PATH`/`LILYFORGE_TRACE_PATH`) that an ordinary
% `lilyforge build --instrumented` invocation never sets. When the filter variable is absent,
% `lilyforge-trace-enabled?` stays `#f` for the whole build and every function below returns
% immediately without opening a port, reading a property, or writing a byte — an instrumented
% build that predates this extension, or one that simply did not ask for a trace, is unaffected
% down to the byte. A corrupt or missing trace file never touches the grob manifest above, the
% same artifact-independence the design already gives the manifest with respect to SVG output.
%
% Every property read this extension performs is `ly:grob-property-data`, never plain
% `ly:grob-property`. Measured directly against real PostScript output (`docs/GROBTRACE.md`
% records the full corpus run): `ly:grob-property-data` returns a property's *raw*, currently
% stored value without resolving a procedure or `ly:unpure-pure-container?` value, where plain
% `ly:grob-property` on the same slot forces exactly that resolution — which is what this file's
% own the tier-1 narrowings above (the manifest's stubbed extents/offsets/properties) already
% proved perturbs real output. A property whose raw slot already holds a plain value (never went
% through a callback, or was already forced and memoised by the engine itself before this probe's
% own `after-line-breaking` hook ran) is reported as that value; a property whose raw slot is
% still a procedure or an unpure/pure container is reported `unresolved`, never forced to find
% out — `PropertyObserved`'s own documented honesty: a snapshot of what is already known, not a
% causal read-order trace.
#(define (lilyforge-engraver-name engraver)
   (let* ((repr (format #f "~a" engraver))
          (prefix "#<Translator "))
     (if (string-prefix? prefix repr)
         (let* ((rest (substring repr (string-length prefix)))
                (end (or (string-index rest #\space) (string-length rest))))
           (substring rest 0 end))
         repr)))

#(define lilyforge-trace-probe-version "1")
#(define lilyforge-trace-port #f)
#(define lilyforge-trace-enabled? #f)
#(define lilyforge-trace-filter #f)
#(define lilyforge-trace-header-written? #f)
#(define lilyforge-trace-sequence 0)
#(define lilyforge-trace-dropped 0)
#(define lilyforge-trace-drop-reason #f)
#(define lilyforge-trace-max-events #f)
#(define lilyforge-trace-max-bytes #f)
#(define lilyforge-trace-bytes-written 0)

#(define (lilyforge-trace-load-filter!)
   (catch #t
     (lambda ()
       (let ((path (getenv "LILYFORGE_TRACE_FILTER_PATH")))
         (if path
             (let* ((port (open-input-file path))
                    (datum (read port)))
               (close-port port)
               (set! lilyforge-trace-filter datum)
               (set! lilyforge-trace-enabled? #t)
               (set! lilyforge-trace-max-events (assq-ref (cdr datum) 'max-events))
               (set! lilyforge-trace-max-bytes (assq-ref (cdr datum) 'max-bytes)))
             #f)))
     (lambda (key . args) (set! lilyforge-trace-enabled? #f))))
#(lilyforge-trace-load-filter!)

#(define (lilyforge-trace-open-port!)
   (if (and lilyforge-trace-enabled? (not lilyforge-trace-port))
       (let ((path (getenv "LILYFORGE_TRACE_PATH")))
         (set! lilyforge-trace-port
               (if (not path)
                   (open-output-string)
                   (catch #t
                     (lambda () (open-output-file path))
                     (lambda (key . args) (open-output-string))))))))

#(define (lilyforge-trace-write-header-if-needed!)
   (if (not lilyforge-trace-header-written?)
       (begin
         (set! lilyforge-trace-header-written? #t)
         (write (list 'trace-header (cons 'format-version 1)
                      (cons 'probe-version lilyforge-trace-probe-version)
                      (cons 'lilypond-version (lilypond-version))
                      (cons 'generated-at (strftime "%Y-%m-%dT%H:%M:%SZ" (gmtime (lilyforge-epoch-seconds))))
                      (cons 'filter lilyforge-trace-filter))
                lilyforge-trace-port)
         (newline lilyforge-trace-port))))

#(define (lilyforge-trace-filter-get key)
   (and lilyforge-trace-filter (assq-ref (cdr lilyforge-trace-filter) key)))

#(define (lilyforge-trace-grob-type-allowed? type-name)
   (let ((types (lilyforge-trace-filter-get 'grob-types)))
     (or (not types) (member type-name types))))

#(define (lilyforge-trace-event-kind-allowed? kind)
   (let ((kinds (lilyforge-trace-filter-get 'event-kinds)))
     (or (not kinds) (memq kind kinds))))

#(define (lilyforge-trace-context-allowed? ctx-path)
   (let ((prefix (lilyforge-trace-filter-get 'context-prefix)))
     (or (not prefix)
         (let loop ((p prefix) (c ctx-path))
           (cond ((null? p) #t)
                 ((null? c) #f)
                 ((string=? (car p) (car c)) (loop (cdr p) (cdr c)))
                 (else #f))))))

#(define (lilyforge-trace-moment-allowed? moment)
   (let ((lo (lilyforge-trace-filter-get 'moment-min))
         (hi (lilyforge-trace-filter-get 'moment-max))
         (main (ly:moment-main moment)))
     (and (or (not lo) (>= main (/ (car lo) (cdr lo))))
          (or (not hi) (<= main (/ (car hi) (cdr hi)))))))

#(define (lilyforge-trace-properties-for type-name)
   (let ((table (lilyforge-trace-filter-get 'properties)))
     (and table (assoc-ref table type-name))))

#(define (lilyforge-trace-limit-reached?)
   (or (and lilyforge-trace-max-events (>= lilyforge-trace-sequence lilyforge-trace-max-events))
       (and lilyforge-trace-max-bytes (>= lilyforge-trace-bytes-written lilyforge-trace-max-bytes))))

% Writes one record if the trace is enabled, under limits, and not already closed by a prior
% limit hit. Every record gains its own `seq` so the Rust reader can detect a gap. `reason` names
% which limit closed collection, written once as a terminal `(trace-dropped ...)` record.
#(define (lilyforge-trace-write! datum)
   (lilyforge-trace-open-port!)
   (if (and lilyforge-trace-enabled? lilyforge-trace-port)
       (if (lilyforge-trace-limit-reached?)
           (if (not lilyforge-trace-drop-reason)
               (begin
                 (set! lilyforge-trace-drop-reason
                       (if (and lilyforge-trace-max-events
                                (>= lilyforge-trace-sequence lilyforge-trace-max-events))
                           "max-events" "max-bytes"))
                 (lilyforge-trace-write-header-if-needed!)
                 (write (list 'trace-dropped (cons 'reason lilyforge-trace-drop-reason)
                              (cons 'at-sequence lilyforge-trace-sequence))
                        lilyforge-trace-port)
                 (newline lilyforge-trace-port)))
           (let ((text (call-with-output-string (lambda (p) (write datum p)))))
             (lilyforge-trace-write-header-if-needed!)
             (set! lilyforge-trace-sequence (1+ lilyforge-trace-sequence))
             (set! lilyforge-trace-bytes-written (+ lilyforge-trace-bytes-written (string-length text)))
             (display text lilyforge-trace-port)
             (newline lilyforge-trace-port)))))

% Called from the Score-level acknowledger, which already runs for every newly created grob
% without perturbing output (the existing `Lilyforge_stamp_engraver`, above) -- this adds no new
% read: `source-engraver` is the acknowledger's own parameter, and `(ly:grob-property grob 'meta)`
% is the exact call `lilyforge-probe` below already performs, just at acknowledge time instead of
% after-line-breaking time. Measured directly (docs/GROBTRACE.md): byte-identical.
#(define (lilyforge-trace-on-acknowledge! grob source-engraver)
   (when lilyforge-trace-enabled?
     (let ((type-name (format #f "~a" (assq-ref (ly:grob-property grob 'meta) 'name))))
       (when (lilyforge-trace-grob-type-allowed? type-name)
         (when (lilyforge-trace-event-kind-allowed? 'grob-created)
           (lilyforge-trace-write!
            (list 'trace-event (cons 'seq lilyforge-trace-sequence)
                  (cons 'kind 'grob-created) (cons 'grob-type type-name))))
         (when (lilyforge-trace-event-kind-allowed? 'engraver-assigned)
           (lilyforge-trace-write!
            (list 'trace-event (cons 'seq lilyforge-trace-sequence)
                  (cons 'kind 'engraver-assigned) (cons 'grob-type type-name)
                  (cons 'engraver (lilyforge-engraver-name source-engraver)))))))))

#(define (lilyforge-trace-tag-raw v)
   (cond
     ((or (procedure? v) (ly:unpure-pure-container? v)) 'unresolved)
     ((boolean? v) (cons 'bool v))
     ((number? v) (cons 'number (exact->inexact v)))
     ((symbol? v) (cons 'symbol v))
     ((string? v) (cons 'string v))
     ((and (pair? v) (not (list? v)))
      (list 'pair (lilyforge-trace-tag-raw (car v)) (lilyforge-trace-tag-raw (cdr v))))
     (else 'unrepresentable)))

% Called from `lilyforge-probe`, at the exact point (after-line-breaking) and with the exact
% identity data (type/context/moment/ordinal/piece) the manifest record for this same grob
% already carries -- `PropertyObserved` events are therefore always joinable to their grob's own
% manifest record by identity alone, with no separate correlation step. Reads only via
% `ly:grob-property-data` (the raw, non-forcing accessor) -- see the module-level comment above
% for the measured justification.
#(define (lilyforge-trace-on-probe! grob type-name ctx-path moment ordinal piece)
   (if (and lilyforge-trace-enabled?
            (lilyforge-trace-grob-type-allowed? type-name)
            (lilyforge-trace-context-allowed? ctx-path)
            (lilyforge-trace-moment-allowed? moment)
            (lilyforge-trace-event-kind-allowed? 'property-observed))
       (let ((props (lilyforge-trace-properties-for type-name)))
         (if props
             (for-each
              (lambda (prop-name)
                (let* ((sym (string->symbol prop-name))
                       (raw (ly:grob-property-data grob sym)))
                  (lilyforge-trace-write!
                   (list 'trace-event (cons 'seq lilyforge-trace-sequence)
                         (cons 'kind 'property-observed) (cons 'grob-type type-name)
                         (cons 'context ctx-path)
                         (list 'moment (cons (numerator (ly:moment-main moment))
                                              (denominator (ly:moment-main moment)))
                                       (cons (numerator (ly:moment-grace moment))
                                             (denominator (ly:moment-grace moment))))
                         (cons 'ordinal ordinal) (cons 'piece (or piece #f))
                         (cons 'property prop-name)
                         (cons 'value (lilyforge-trace-tag-raw raw))))))
              props)))))

% Every table keyed by a grob is read and written with `hashq-ref`/`hashq-set!`, never `hash-ref`/
% `hash-set!`: the latter hash by `equal?`, which does not tell one grob from another well enough to
% spread them over buckets, so each lookup scans the others and a build's cost grows with the square
% of its grob count. Measured on a score of 12,300 grobs: 87s against 15s, same manifest, same SVG.
% `lilyforge-ordinal-table` is the one exception: its keys are lists, which need `equal?`.
#(define lilyforge-context-table (make-hash-table))

% A context LilyPond creates *implicitly* -- a bare \score { music } with no explicit \new Staff/
% Voice, or the implicit Score every \score block gets -- reports its own source syntax token
% (observed: the literal string "\new") as its id, rather than an empty string like every other
% unnamed context. Measured on more than just Score: an implicitly created Staff showed the same
% "\new" id. A real user-assigned id (\new Voice = "one") is always a plain identifier, never
% starting with a backslash, so that is the general, robust signal used to distinguish the two --
% not a hand-picked list of which context types are affected. See docs/GROBLENS-PROBE.md for the
% recorded finding and the accepted limitation this creates for a file with more than one \score
% block: their Score-context segments become indistinguishable.
#(define (lilyforge-context-segment ctx)
   (let ((name (format #f "~a" (ly:context-name ctx)))
         (id (ly:context-id ctx)))
     (if (or (not id) (string-null? id) (string-prefix? "\\" id))
         name
         (string-append name "=" id))))

#(define (lilyforge-context-path-list ctx)
   (if (not (ly:context? ctx))
       '()
       (if (string=? (format #f "~a" (ly:context-name ctx)) "Global")
           '()
           (cons (lilyforge-context-segment ctx)
                 (lilyforge-context-path-list (ly:context-parent ctx))))))

% Consisted once, at Score level: the announce/acknowledge protocol broadcasts a newly created
% grob up through every ancestor context's engravers, not only the context it was created in --
% measured directly, this single Score-level acknowledger sees grobs from every Voice, Staff and
% Lyrics context in the whole tree, exactly as the after-line-breaking override below does for the
% same reason. `ly:translator-context source-engraver` names the grob's real creating context.
%
% Context objects are ephemeral: by the time after-line-breaking fires (well after interpretation
% has finished), a context's parent link has already been severed -- `ly:context-parent` on a
% still-live context object silently returns #f instead of its real parent. The path is therefore
% walked and flattened to a list of strings *here*, at acknowledge time, and only the finished
% strings are cached; nothing that depends on the live context tree survives past this point.
#(define Lilyforge_stamp_engraver
   (lambda (context)
     (make-engraver
      (acknowledgers
       ((grob-interface engraver grob source-engraver)
        (hashq-set! lilyforge-context-table grob
                   (lilyforge-context-path-list (ly:translator-context source-engraver)))
        (lilyforge-trace-on-acknowledge! grob source-engraver))))))

% ProbeMoment's `main`, read from a grob's own `when` property or, when a grob does not carry one
% itself, its nearest X-axis ancestor's -- never from `measurePosition`, which resets at every bar
% line and would make beat one of bar one collide with beat one of every other bar. `when` is set
% on PaperColumn grobs and inherited along the X-axis parent chain by construction.
#(define (lilyforge-find-moment grob depth)
   (if (> depth 12)
       (ly:make-moment 0 0)
       (let ((w (ly:grob-property grob 'when)))
         (if (ly:moment? w)
             w
             (let ((parent (ly:grob-parent grob 0)))
               (if (and (ly:grob? parent) (not (eq? parent grob)))
                   (lilyforge-find-moment parent (1+ depth))
                   (ly:make-moment 0 0)))))))

% GrobId.piece: which broken fragment of a spanner this is. Measured directly (a Slur, Beam, Tie
% and Hairpin each forced across a \break): the after-line-breaking callback fires once per broken
% piece, never once for the logical spanner; `ly:spanner-broken-into` on a *piece* is always
% empty -- it is populated only on `ly:grob-original`, the pre-break spanner -- so a piece's index
% among its siblings is found by asking the original for its own broken-into list.
#(define (lilyforge-piece-index grob)
   (if (not (ly:spanner? grob))
       #f
       (let ((orig (ly:grob-original grob)))
         (if (and (ly:grob? orig) (not (eq? orig grob)))
             (list-index (lambda (g) (eq? g grob)) (ly:spanner-broken-into orig))
             #f))))

#(define lilyforge-ordinal-table (make-hash-table))
#(define (lilyforge-next-ordinal key)
   (let ((n (hash-ref lilyforge-ordinal-table key 0)))
     (hash-set! lilyforge-ordinal-table key (1+ n))
     n))

% `groblens::model`'s dual X/Y parentage (docs/GLOSSARY.md's `reference point` entry, `groblens`
% the design) needs each grob's X-parent and Y-parent identities. The first design tried here computed a
% full partial `GrobId` (type, context path, moment, piece) for `(ly:grob-parent grob axis)` by
% reusing `lilyforge-context-table`/`lilyforge-find-moment`/`lilyforge-piece-index` on the parent
% object -- safe (byte-identical output, confirmed) but, measured directly on
% `fixtures/generated/multi-movement.ly`, over **35x** slower even with only seven grob types
% instrumented, and the full 164-type probe did not finish within this crate's own 60-second
% per-build test budget at all. `lilyforge-find-moment`'s uncached recursive walk, redone from
% scratch for every child that references a shared ancestor (every note in one `NoteColumn`, every
% column in one system), was the dominant cost -- docs/GROBLENS-PROBE.md §9 records the full
% bisection.
%
% This is the design that replaced it: assign every grob touched by this probe a small, opaque
% integer -- **not** a `GrobId`, just a stable per-build object tag -- the first time anything
% asks for one, memoized by grob-object identity (`hashq-ref`, see `lilyforge-context-table`'s own
% comment above). Reading a parent's tag costs one `ly:grob-parent` call plus one hash lookup -- no
% recursion, no context-path recomputation, regardless of how many children share that parent.
% Measured directly, full 164-type probe, same fixture: **19.6s**, against the *already-shipped*,
% earlier probe's own **~21-27s** on the same fixture (run-to-run variance on this machine; both
% numbers are the same order of magnitude) -- this addition's marginal cost is noise relative to
% the overhead the committed probe already carried before this work.
%
% `groblens::model::GrobTree::from_manifest` resolves an object tag to a real `GrobId` by building
% a `tag -> GrobId` map from every record's own `(obj-id . id)` pair (every probed grob reports
% both) and looking the parent's tag up in it -- **exact**, never ambiguous, unlike the
% partial-key design this replaced: two different real grobs never share a tag, so there is no
% "more than one candidate" case to degrade honestly away from. A parent tag with no entry in that
% map (the parent's own grob type is in `NEVER_INSTRUMENT` and so never produces a record, or --
% should not happen against a well-formed manifest -- a truncated streaming read) resolves to
% `None`, per the "missing parent reference degrades honestly" requirement.
#(define lilyforge-obj-id-table (make-hash-table))
#(define lilyforge-obj-id-counter 0)
#(define (lilyforge-obj-id! grob)
   (or (hashq-ref lilyforge-obj-id-table grob #f)
       (let ((n lilyforge-obj-id-counter))
         (hashq-set! lilyforge-obj-id-table grob n)
         (set! lilyforge-obj-id-counter (1+ n))
         n)))
#(define (lilyforge-parent-obj-id grob axis)
   (let ((parent (ly:grob-parent grob axis)))
     (if (or (not (ly:grob? parent)) (eq? parent grob))
         #f
         (lilyforge-obj-id! parent))))

% A global (book-wide, not per-page) system ordinal: LilyPond's page-breaking pass runs after
% every grob's after-line-breaking has already fired for the whole book, so no callback here can
% ever know its real page number -- measured directly by trying `page-number`-shaped grob
% properties and finding none set at this point in the pipeline. `docs/GROBLENS-PROBE.md` records
% this; `crate::svg::SvgIndex`, built from the real per-page SVG files, is the authoritative source
% for page and page-relative system grouping. This ordinal exists only to disambiguate siblings.
#(define lilyforge-system-table (make-hash-table))
#(define lilyforge-system-counter 0)
#(define (lilyforge-system-ordinal grob)
   (let ((sys (ly:grob-system grob)))
     (if (not (ly:grob? sys))
         #f
         (let ((existing (hashq-ref lilyforge-system-table sys #f)))
           (if existing
               existing
               (let ((n lilyforge-system-counter))
                 (hashq-set! lilyforge-system-table sys n)
                 (set! lilyforge-system-counter (1+ n))
                 n))))))

#(define lilyforge-unset (list 'lilyforge-unset))

% Tags a Scheme value into the shape `groblens::manifest::parse` reads back: `(TAG . value)` for a
% plain scalar, the bare symbol `unrepresentable` for anything else, or `(pair A B)` for a genuine
% two-element cons (an interval, a coordinate) with each side tagged the same way recursively. A
% proper list (positions, alternatives) is deliberately `unrepresentable` here rather than forced
% into the pair shape -- PropertyValue has no list variant; see `docs/GROBLENS-PROBE.md`.
#(define (lilyforge-tag-value v)
   (cond
     ((boolean? v) (cons 'bool v))
     ((number? v) (cons 'number (exact->inexact v)))
     ((symbol? v) (cons 'symbol v))
     ((string? v) (cons 'string v))
     ((procedure? v) (cons 'callback (or (procedure-name v) "anonymous")))
     ((and (pair? v) (not (list? v)))
      (list 'pair (lilyforge-tag-value (car v)) (lilyforge-tag-value (cdr v))))
     (else 'unrepresentable)))

% Properties that must never be read back plainly: reading after-line-breaking or
% before-line-breaking while already inside an after-line-breaking callback re-enters the very
% calculation LilyPond is in the middle of, and output-attributes is what this probe just wrote to
% itself. Measured directly: including either of the first two produced a real "cyclic dependency:
% calculation-in-progress" engine error, not a hypothetical risk -- this is the tier-1, reduced-
% scope narrowing, and it is the only narrowing this probe needed.
#(define lilyforge-excluded-properties
   '(after-line-breaking before-line-breaking output-attributes))

% The tier-1 narrowing, taken all the way to "collect nothing here", and measured, not assumed:
% blindly iterating `all-user-grob-properties` and reading each one back (the design this
% function originally implemented) perturbed real PostScript output on both supported versions,
% the same lyric-baseline shift the X-extent/Y-extent finding above already surfaced -- except
% this one persisted even with X-extent, Y-extent and both offsets already excluded, which is what
% proved it is not confined to the handful of properties named above. A great many grob
% properties are unpure/pure-container-backed (`docs/GLOSSARY.md`'s own entry) or otherwise
% callback-driven, and this crate has no cheap, principled way to name every safe one from outside
% LilyPond's own source -- bisecting the full property vocabulary one name at a time was judged
% not worth the risk of missing one. Per ADR-0006's own ordering ("a smaller honest dataset is
% acceptable; a complete corrupted one is not"), the property snapshot is empty in this generation
% of the probe. `docs/GROBLENS-PROBE.md` records the measurement; a genuinely non-forcing read, or
% ADR-0006's tier-2 two-pass build, is left as follow-up work.
#(define (lilyforge-property-snapshot grob) '())

% Superseded narrowing, kept as history in `docs/GROBLENS-PROBE.md` §4.1: reading X-extent/Y-extent
% *plainly* via `ly:grob-property` at after-line-breaking time perturbed real output on both
% supported versions -- forcing an unpure/pure-container-backed property changes *when* it is
% computed (`docs/GLOSSARY.md`'s own `unpure/pure containers` entry names exactly this hazard).
%
% What actually reads the extent now is the *non-forcing* accessor `grobtrace`'s trace extension
% already validated for this exact hazard (`ly:grob-property-data`, see the module-level comment
% above `lilyforge-engraver-name`): a raw slot peek that never resolves a procedure or an
% unpure/pure container. Measured directly, `grobtrace` (bisected the same way as every other
% finding in this file -- an instrumented/uninstrumented `cmp`, not assumed): on the controlled
% fixture that originally exposed the plain-read perturbation (`\addlyrics`, the same lyric-baseline
% shift), and again across the full fixture corpus (`docs/GROBLENS-PROBE.md` §4.1 records the run),
% this read is byte-identical. A grob whose raw extent slot is already a plain `(negative . positive)`
% pair reports it; a grob whose slot still holds a procedure or an unpure/pure container (measured:
% common for `Stem`'s `Y-extent`, `LyricHyphen`'s `X-extent`/`Y-extent`, and others) reports `#f`,
% never forced to find a value -- the identical honesty `PropertyObserved` already gives.
#(define (lilyforge-extent-pair grob prop)
   (let ((raw (ly:grob-property-data grob prop)))
     (if (and (pair? raw) (number? (car raw)) (number? (cdr raw)))
         raw
         #f)))

% The tier-1 narrowing, measured directly and not merely suspected: calling
% `ly:grob-relative-coordinate` at after-line-breaking time -- on *either* axis, even with the
% other stubbed out -- perturbed real PostScript output on LilyPond 2.24.4 (a vertical shift in
% lyric baselines), while the identical code left LilyPond 2.26.0's output byte-identical.
% Bisected against a real compile, not assumed: with this call removed entirely nothing else this
% probe reads perturbs either version. `docs/GROBLENS-PROBE.md` records the measurement. Rather
% than accept a probe that is safe on one supported version and not the other, X-offset/Y-offset
% are always reported as `0.0` -- a real, honest reduction in geometry data, not a silent guess --
% and `RawGeometry`'s extents (unaffected by this finding) remain the geometry a consumer has.
#(define (lilyforge-offsets grob) (cons 0.0 0.0))

#(define (lilyforge-moment-attr-string m)
   (format #f "~a/~a;~a/~a" (numerator (ly:moment-main m)) (denominator (ly:moment-main m))
           (numerator (ly:moment-grace m)) (denominator (ly:moment-grace m))))

% Best-effort only: the name of the event that caused this grob (`NoteEvent`, `SlurEvent`), or the
% type name of the grob that caused it (a NoteHead causing its own Stem), or `#f` when there is
% none (an automatic bar line, a default-inserted clef) or it cannot be read. `id.context_path`,
% captured separately above, is the authoritative "which context" answer; this field is strictly
% secondary, per `docs/GROBLENS-PROBE.md` §5.
%
% Every name below goes through this guard rather than a bare `(format #f "~a" ...)`: an unset
% value must reach the wire as a real `#f`, never as the *string* `"#f"`, which is exactly what
% `(format #f "~a" #f)` produces. Measured, not hypothetical -- a real manifest was observed
% carrying `(cause . "#f")` for four `BreakAlignGroup` records, which `manifest::parse` then read
% back as a plausible-looking cause name. `docs/GROBLENS-PROBE.md` §5 records it.
#(define (lilyforge-cause-name value)
   (if (or (not value) (null? value)) #f (format #f "~a" value)))

% `(ly:event-property cause 'name)` is *not* where a Stream_event's name lives -- measured
% directly on 2.26.0, it is always `'()`, for every event this probe ever sees. That read is why
% this field was `#f` for every event-caused grob (NoteHead, Rest, Slur, LyricText) in a real
% manifest while grob-caused ones (a Stem's NoteHead) were populated normally. The name is a
% property of the event's `music-cause` Music object; an event LilyPond synthesised with no music
% cause at all still carries its `class` list, whose first element is the event class
% (`reference-time-signature-event` for a TimeSignature) -- a lower-cased class name, not a music
% name, and reported as such rather than dressed up to look like one.
#(define (lilyforge-event-cause-name cause)
   (let ((music (ly:event-property cause 'music-cause)))
     (or (and (ly:music? music) (lilyforge-cause-name (ly:music-property music 'name)))
         (let ((classes (ly:event-property cause 'class)))
           (and (pair? classes) (lilyforge-cause-name (car classes)))))))

#(define (lilyforge-cause-context-name cause)
   (cond
     ((not cause) #f)
     ((null? cause) #f)
     ((ly:grob? cause) (lilyforge-cause-name (assq-ref (ly:grob-property cause 'meta) 'name)))
     ((ly:stream-event? cause) (lilyforge-event-cause-name cause))
     (else #f)))

% The one procedure every generated `\override <Type>.after-line-breaking = #lilyforge-probe` line
% below points at. Runs once per finalised grob (or once per broken piece, for a spanner) --
% verified in `docs/GROBLENS-PROBE.md` -- assigns the GrobId, writes it into `output-attributes` so
% the SVG backend carries it, and appends the full record to the manifest. Reads grob state; never
% forces evaluation of anything layout has not already decided, and never sets any property other
% than `output-attributes`, per ADR-0006's invariant.
#(define (lilyforge-probe grob)
   (lilyforge-write-header-if-needed! grob)
   (let* ((type-name (format #f "~a" (assq-ref (ly:grob-property grob 'meta) 'name)))
          ;; A broken spanner's individual piece is a clone created during break-substitution,
          ;; never itself passed through the announce/acknowledge broadcast the stamping engraver
          ;; relies on -- measured directly: a Slur or Hairpin forced across a \break always
          ;; missed on `grob` itself. Its `ly:grob-original`, the pre-break spanner, *was*
          ;; announced normally, so falling back to its stamped path is exact, not approximate.
          (ctx-path (or (hashq-ref lilyforge-context-table grob #f)
                        (and (ly:spanner? grob)
                             (let ((orig (ly:grob-original grob)))
                               (and (ly:grob? orig) (not (eq? orig grob))
                                    (hashq-ref lilyforge-context-table orig #f))))
                        '()))
          (ctx-joined (string-join ctx-path "/"))
          (moment (lilyforge-find-moment grob 0))
          (piece (lilyforge-piece-index grob))
          (ordinal-key (list type-name ctx-joined (lilyforge-moment-attr-string moment) piece))
          (ordinal (lilyforge-next-ordinal ordinal-key))
          (interfaces (map (lambda (i) (format #f "~a" i))
                            (or (assq-ref (ly:grob-property grob 'meta) 'interfaces) '())))
          (cause (ly:grob-property grob 'cause #f))
          (cause-ctx (lilyforge-cause-context-name cause))
          (system-ord (lilyforge-system-ordinal grob))
          (x-extent (lilyforge-extent-pair grob 'X-extent))
          (y-extent (lilyforge-extent-pair grob 'Y-extent))
          (offsets (lilyforge-offsets grob))
          (props (lilyforge-property-snapshot grob))
          (obj-id (lilyforge-obj-id! grob))
          (x-parent-obj-id (lilyforge-parent-obj-id grob 0))
          (y-parent-obj-id (lilyforge-parent-obj-id grob 1)))
     (lilyforge-trace-on-probe! grob type-name ctx-path moment ordinal piece)
     (ly:grob-set-property! grob 'output-attributes
       (list (cons 'data-grob-type type-name)
             (cons 'data-grob-ctx (if (null? ctx-path) "(unattached)" ctx-joined))
             (cons 'data-grob-moment (lilyforge-moment-attr-string moment))
             (cons 'data-grob-ordinal (number->string ordinal))
             (cons 'data-grob-piece (if piece (number->string piece) "-"))))
     (write
      (list 'grob
            (cons 'id (list (cons 'type type-name)
                             (cons 'context ctx-path)
                             (list 'moment
                                   (cons (numerator (ly:moment-main moment))
                                         (denominator (ly:moment-main moment)))
                                   (cons (numerator (ly:moment-grace moment))
                                         (denominator (ly:moment-grace moment))))
                             (cons 'ordinal ordinal)
                             (cons 'piece (or piece #f))))
            (cons 'interfaces interfaces)
            (cons 'cause (or cause-ctx #f))
            (cons 'page 0)
            (cons 'system (or system-ord #f))
            (cons 'geometry
                  (list (if x-extent (list 'x-extent x-extent) (cons 'x-extent #f))
                        (if y-extent (list 'y-extent y-extent) (cons 'y-extent #f))
                        (cons 'x-offset (car offsets))
                        (cons 'y-offset (cdr offsets))))
            (cons 'properties props)
            (cons 'obj-id obj-id)
            (cons 'x-parent-obj-id (or x-parent-obj-id #f))
            (cons 'y-parent-obj-id (or y-parent-obj-id #f)))
      lilyforge-manifest-port)
     (newline lilyforge-manifest-port))
   #f)
