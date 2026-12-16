% SPDX-License-Identifier: GPL-3.0-or-later
%
% LilyForge's expressive interpretation (ADR-0013): the settings file that asks
% LilyPond to write a MIDI file which plays what the score says, without changing a single thing the
% score draws. Loaded into LilyPond's own Guile interpreter via `-dinclude-settings`, beside
% `lilyforge-performance.ly` and `groblens`'s probe, and licensed GPL-3.0-or-later for the same
% reason they are (ADR-0010, this directory's README.md).
%
% What it does: it replaces the three score handlers. Every score carrying a `\midi` becomes two —
% the score as written, with every output definition that is not `\midi`, and a `\midi`-only clone
% whose music is interpreted. A `\midi`-only score is interpreted in place; a score without a
% `\midi` is untouched. The clone prints nothing, so engraving is unreachable by construction.
%
% The interpretation is three passes, in this order:
%
%   1. glissando — LilyForge's own, because nothing performs a glissando;
%   2. fermata   — LilyForge's own, because nothing performs a fermata;
%   3. \articulate — LilyPond's own `ly/articulate.ly`, included by name from the installed
%      LilyPond, never copied here and never redistributed.
%
% What it must never do: change what LilyPond draws, or fail a build. Every interpretation runs
% inside a `catch`: a raising pass warns once, naming the score, and that score is emitted exactly
% as written. `crates/lilyplay/tests/expressive.rs` compiles every fixture with and without this
% file and requires byte-identical SVG on every supported LilyPond release.
%
% The seven facts this file is written around — each verified on 2.24.4 and 2.26.0 — are recorded in
% `crates/lilyplay/src/expressive.rs`'s module documentation, because they are the reasons it is
% written the way it is rather than the obvious way.

%%% ------------------------------------------------------------------------------------------------
%%% Configuration. Every knob a user could want is a parser variable, so a project may override it
%%% with `#(set! lf:glissando-maximum 12)` before its scores.
%%% ------------------------------------------------------------------------------------------------

% The most notes a single slide may add. A wider leap strides evenly rather than adding more.
#(define lf:glissando-maximum 24)

% By how much the beat slows for the length of each kind of fermata.
#(define lf:fermata-factors
   '((veryshortfermata . 3/2)
     (shortfermata . 3/2)
     (henzeshortfermata . 3/2)
     (fermata . 2)
     (longfermata . 3)
     (henzelongfermata . 3)
     (verylongfermata . 4)))

% LilyPond's own default beat, `ly/performer-init.ly`: quarter = 60, in whole notes per minute.
#(define lf:default-wholes-per-minute 60/4)

%%% ------------------------------------------------------------------------------------------------
%%% Helpers.
%%% ------------------------------------------------------------------------------------------------

% Prerequisite 3: `Music::get_length` caches into the `length` property, and a score's music has
% already been measured by the time a handler receives it. Rewriting durations under a stale cache
% dilates the music by half — the notes sound their written length while the skips `\articulate`
% adds use the new one. Clearing costs one walk and is done between every pass.
#(define (lf:clear-length! music)
   (if (ly:music? music)
       (begin
         (set! (ly:music-property music 'length) '())
         (let ((element (ly:music-property music 'element)))
           (if (ly:music? element) (lf:clear-length! element)))
         (for-each lf:clear-length! (ly:music-property music 'elements))
         (for-each lf:clear-length! (ly:music-property music 'articulations))))
   music)

% A duration of exactly `wholes` whole notes. Prerequisite 5: 2.24 cannot multiply a duration by a
% factor — `(* duration factor)` is a `wrong-type-arg` there — so every scale is rebuilt here.
#(define (lf:duration wholes)
   (ly:make-duration 0 0 wholes))

% The length of `music`, in whole notes, as an exact rational.
#(define (lf:wholes music)
   (ly:moment-main (ly:music-length music)))

% Prerequisite 6: `tempoWholesPerMinute` takes a moment on 2.24 and an exact rational on 2.26. Ask
% LilyPond which one it accepts rather than deducing it from a version number — this repository
% keeps no version lookup tables.
#(define (lf:tempo-value wholes-per-minute)
   (let ((accepts? (object-property 'tempoWholesPerMinute 'translation-type?)))
     (if (and (procedure? accepts?) (accepts? wholes-per-minute))
         wholes-per-minute
         (ly:make-moment wholes-per-minute))))

% `tempoWholesPerMinute` as an exact rational, whichever of the two shapes it is in, or `#f`.
#(define (lf:wholes-per-minute value)
   (cond ((ly:moment? value) (ly:moment-main value))
         ((and (number? value) (exact? value) (positive? value)) value)
         (else #f)))

% A `Score`-level set of `tempoWholesPerMinute`, which is what a fermata slows the beat with:
% never a `\tempo` (2.24 fails a build over a fractional metronome count) and never a duration
% change (Prerequisite 4).
#(define (lf:tempo-set wholes-per-minute)
   (context-spec-music
    (make-property-set 'tempoWholesPerMinute (lf:tempo-value wholes-per-minute))
    'Score))

% The events that may carry an articulation on `music`, whether it has been wrapped into an
% `EventChord` (a note) or keeps them in `articulations` (a multi-measure rest, an unwrapped event).
#(define (lf:attached-events music)
   (append (ly:music-property music 'elements)
           (ly:music-property music 'articulations)))

% The articulation types attached to `music`. A multi-measure rest carries its marks as
% `MultiMeasureArticulationEvent`s rather than `ArticulationEvent`s, so `R1\fermata` is found too.
#(define (lf:articulation-types music)
   (filter symbol?
           (map (lambda (event)
                  (and (ly:music? event)
                       (memq (ly:music-property event 'name)
                             '(ArticulationEvent MultiMeasureArticulationEvent))
                       (ly:music-property event 'articulation-type)))
                (lf:attached-events music))))

% Whether `music` already carries an articulation `\articulate` shortens or lengthens it by, in
% which case LilyForge must not add a `tenuto` of its own and overrule the author.
#(define (lf:has-length-articulation? music)
   (any (lambda (type) (memq type '(staccato staccatissimo portato tenuto)))
        (lf:articulation-types music)))

% Hold `music` to its written end under `\articulate`, which otherwise takes its usual eighth off
% every unmarked note. A `tenuto` is `ac:tenutoFactor`, which is 1/1.
%
% Only an event chord: that is what `\articulate` shortens. A multi-measure rest it rewrites into a
% skip between bar checks, whose length it never touches.
#(define (lf:hold! music)
   (if (and (eq? 'EventChord (ly:music-property music 'name))
            (not (lf:has-length-articulation? music)))
       (set! (ly:music-property music 'elements)
             (append (ly:music-property music 'elements)
                     (list (make-articulation 'tenuto)))))
   music)

% The single `NoteEvent` of an event chord that carries exactly one note and nothing else that
% sounds, or `#f`. A chord, a rest, a skip and a multi-measure rest all answer `#f`.
#(define (lf:lone-note music)
   (and (ly:music? music)
        (eq? 'EventChord (ly:music-property music 'name))
        (let ((sounding (filter (lambda (event)
                                  (memq (ly:music-property event 'name)
                                        '(NoteEvent RestEvent SkipEvent
                                          MultiMeasureRestEvent ClusterNoteEvent)))
                                (ly:music-property music 'elements))))
          (and (= 1 (length sounding))
               (eq? 'NoteEvent (ly:music-property (car sounding) 'name))
               (ly:pitch? (ly:music-property (car sounding) 'pitch))
               (car sounding)))))

%%% ------------------------------------------------------------------------------------------------
%%% the glissando pass.
%%%
%%% Neither LilyPond nor `articulate.ly` performs a glissando. **A glissando lasts its written
%%% note's whole length**: the note and a run of copies share that length in equal parts, the
%%% written pitch first, so the run leaves the written note at its onset and lands exactly on the
%%% target's onset and pitch. A glissando between chords, into a rest, a skip or the end of the
%%% music, or onto the note's own pitch, is left exactly as written.
%%%
%%% The run is chromatic because a MIDI file LilyPond writes can carry no pitch bend of the music's
%%% own. Each copy is marked `lilyforge-slide`, which the performance trace records, and playback
%%% sounds a marked run as one held note bending continuously into the target (ADR-0013, amended);
%%% the MIDI file itself keeps the chromatic run.
%%%
%%% A semitone has no pitch between its two notes, so its run is a single copy of the written note
%%% itself, **tied** to it: the MIDI file sounds the written note exactly as written, one held note
%%% with no attack of its own at the copy, and the trace still records the copy, marked, which is
%%% what tells playback the note slides.
%%% ------------------------------------------------------------------------------------------------

% The chromatic spelling of a semitone offset from middle C: `(notename . alteration)`, alteration
% in LilyPond's own whole-tone unit, where 1/2 is a sharp.
#(define lf:chromatic-spelling
   (list (cons 0 0) (cons 0 1/2) (cons 1 0) (cons 1 1/2) (cons 2 0) (cons 3 0)
         (cons 3 1/2) (cons 4 0) (cons 4 1/2) (cons 5 0) (cons 5 1/2) (cons 6 0)))

#(define (lf:pitch-of-semitones semitones)
   (let* ((octave (floor (/ semitones 12)))
          (spelling (list-ref lf:chromatic-spelling (- semitones (* 12 octave)))))
     (ly:make-pitch octave (car spelling) (cdr spelling))))

% The pitches strictly between `from` and `to`, at most `lf:glissando-maximum` of them: every
% chromatic step when the leap is narrow enough, and an even stride when it is not. Either way the
% run stops one step short, because the target's own note sounds the target's pitch.
#(define (lf:slide-pitches from to)
   (let* ((distance (- to from))
          (wanted (- (abs distance) 1))
          (count (min wanted (max 0 lf:glissando-maximum))))
     (map (lambda (index)
            (lf:pitch-of-semitones
             (+ from (round (/ (* index distance) (+ count 1))))))
          (iota count 1))))

% The next element of a sequence that occupies time. Anything of zero length — a tempo change, a
% property set, a bar check, a mark — is passed over; the first thing that sounds, or rests, stops
% the search.
#(define (lf:next-sounding elements)
   (cond ((null? elements) #f)
         ((and (ly:music? (car elements))
               (not (zero? (lf:wholes (car elements)))))
          (car elements))
         (else (lf:next-sounding (cdr elements)))))

% `music`, if it is an event chord carrying a `GlissandoEvent` and exactly one note, rewritten as
% the written note plus its slide towards `target`; `#f` when any of the conditions fails, in
% which case the caller leaves the glissando exactly as written.
#(define (lf:glissando-run music target)
   (let ((note (lf:lone-note music))
         (goal (lf:lone-note target)))
     (and note
          goal
          (any (lambda (event)
                 (and (ly:music? event)
                      (eq? 'GlissandoEvent (ly:music-property event 'name))))
               (ly:music-property music 'elements))
          (let* ((from (ly:pitch-semitones (ly:music-property note 'pitch)))
                 (to (ly:pitch-semitones (ly:music-property goal 'pitch)))
                 (leap (abs (- to from)))
                 (tied (= leap 1))
                 (pitches (cond (tied (list (ly:music-property note 'pitch)))
                                ((>= leap 2) (lf:slide-pitches from to))
                                (else '()))))
            (and (pair? pitches)
                 (let* ((total (lf:wholes music))
                        (step (/ total (+ 1 (length pitches))))
                        (head step))
                   (set! (ly:music-property note 'duration) (lf:duration head))
                   (lf:clear-length! music)
                   (lf:hold! music)
                   (if tied
                       (set! (ly:music-property music 'elements)
                             (append (ly:music-property music 'elements)
                                     (list (make-music 'TieEvent)))))
                   (make-sequential-music
                    (cons music
                          (map (lambda (pitch)
                                 (let ((copy (ly:music-deep-copy note)))
                                   (set! (ly:music-property copy 'pitch) pitch)
                                   (set! (ly:music-property copy 'duration) (lf:duration step))
                                   ;; Prerequisite 7: the copy carries the written note's origin, so
                                   ;; the trace still names the source the proofreader is reading.
                                   (set! (ly:music-property copy 'articulations) '())
                                   ;; The trace marks it as a step of a slide, so that playback
                                   ;; can sound the run as one continuous bend
                                   ;; (`lilyplay::slide`). Nothing LilyPond performs reads it.
                                   (set! (ly:music-property copy 'lilyforge-slide) #t)
                                   (lf:clear-length! copy)
                                   (make-music 'EventChord
                                               'origin (ly:music-property music 'origin)
                                               'elements
                                               (list copy (make-articulation 'tenuto)))))
                               pitches)))))))))

#(define (lf:glissando-sequence elements)
   (let loop ((remaining elements) (done '()))
     (if (null? remaining)
         (reverse! done)
         (let* ((current (car remaining))
                (target (lf:next-sounding (cdr remaining)))
                (run (and (ly:music? current)
                          (ly:music? target)
                          (lf:glissando-run current target))))
           (loop (cdr remaining) (cons (or run current) done))))))

#(define (lf:glissando-pass! music)
   (if (ly:music? music)
       (begin
         (let ((element (ly:music-property music 'element)))
           (if (ly:music? element) (lf:glissando-pass! element)))
         (for-each lf:glissando-pass! (ly:music-property music 'elements))
         (if (eq? 'SequentialMusic (ly:music-property music 'name))
             (set! (ly:music-property music 'elements)
                   (lf:glissando-sequence (ly:music-property music 'elements))))))
   music)

%%% ------------------------------------------------------------------------------------------------
%%% the fermata pass.
%%%
%%% Prerequisite 4: a fermata must not be lengthened. Lengthening the note desynchronises a voice
%%% that does not carry the mark from one that does, and invalidates every bar check after it.
%%% Slowing `tempoWholesPerMinute` for the length of the marked event does neither: every context
%%% hears it, and no written duration changes.
%%%
%%% The beat is tracked from the music being interpreted, in written order, exactly as the design says:
%%% it starts at LilyPond's own quarter = 60 and follows every `TempoChangeEvent` and every
%%% `tempoWholesPerMinute` property set. A tempo change written *after* a fermata but sounding
%%% before it — a layout no engraver produces — is therefore not seen; that is the one stated limit.
%%% ------------------------------------------------------------------------------------------------

#(define lf:wholes-per-minute-now lf:default-wholes-per-minute)

% The beat `music` establishes, if it establishes one: LilyPond builds `\tempo 4 = 90` out of a
% `TempoChangeEvent` and a `Score`-level set of `tempoWholesPerMinute`, and either shape is read.
#(define (lf:tempo-of music)
   (case (ly:music-property music 'name)
     ((TempoChangeEvent)
      (let ((unit (ly:music-property music 'tempo-unit))
            (count (ly:music-property music 'metronome-count)))
        (and (ly:duration? unit)
             (cond ((number? count) (* (ly:duration->number unit) count))
                   ((and (pair? count) (number? (car count)) (number? (cdr count)))
                    (* (ly:duration->number unit) (/ (+ (car count) (cdr count)) 2)))
                   (else #f)))))
     ((PropertySet)
      (and (eq? 'tempoWholesPerMinute (ly:music-property music 'symbol))
           (lf:wholes-per-minute (ly:music-property music 'value))))
     (else #f)))

% The factor the fermata attached to `music` slows the beat by, or `#f`.
#(define (lf:fermata-factor music)
   (any (lambda (type) (assq-ref lf:fermata-factors type))
        (lf:articulation-types music)))

#(define (lf:slow-around music factor)
   (let ((slow (lf:tempo-set (/ lf:wholes-per-minute-now factor)))
         (restore (lf:tempo-set lf:wholes-per-minute-now)))
     ;; `\articulate` must not take its usual eighth off the marked event, or the beat would
     ;; be restored while the note is still meant to sound.
     (lf:hold! music)
     (make-sequential-music (list slow music restore))))

#(define (lf:fermata-pass! music)
   (if (not (ly:music? music))
       music
       (let ((tempo (lf:tempo-of music)))
         (if tempo (set! lf:wholes-per-minute-now tempo))
         (let ((element (ly:music-property music 'element)))
           (if (ly:music? element)
               (set! (ly:music-property music 'element) (lf:fermata-pass! element))))
         (let ((elements (ly:music-property music 'elements)))
           (if (pair? elements)
               (set! (ly:music-property music 'elements) (map lf:fermata-pass! elements))))
         (let ((factor (lf:fermata-factor music)))
           (if (and factor (positive? (lf:wholes music)))
               (lf:slow-around music factor)
               music)))))

%%% ------------------------------------------------------------------------------------------------
%%% `articulate.ly`.
%%%
%%% Included by name from the installed LilyPond, resolved with `ly:find-file`. It is GPL-3.0-only,
%%% so the combination loaded into Guile is GPLv3 at run time; `docs/LICENSING.md` §5 and this
%%% directory's README.md say so. No LilyForge binary is affected: nothing here is linked.
%%% ------------------------------------------------------------------------------------------------

% The file to look for, so that the degraded path the design describes can be tested on an installation
% that does have `articulate.ly`: a settings file loaded before this one may define
% `lf:articulate-file` as a name no LilyPond ships, and this file keeps that definition.
#(define lf:articulate-file
   (if (defined? 'lf:articulate-file) lf:articulate-file "articulate.ly"))

#(define lf:articulate-found (and (ly:find-file lf:articulate-file) #t))

#(if lf:articulate-found
     (ly:parser-include-string (format #f "\\include \"~a\"" lf:articulate-file))
     (ly:warning
      (format #f
              "LilyForge: articulate.ly is not installed (looked for `~a`): the interpreted MIDI \
carries LilyForge's glissando and fermata passes, but no slurs, ornaments, tremolo unfolding or \
grace timing."
              lf:articulate-file)))

#(define (lf:articulate music)
   (let ((function (and lf:articulate-found (ly:parser-lookup 'articulate))))
     (if (ly:music-function? function)
         ((ly:music-function-extract function) music)
         music)))

%%% ------------------------------------------------------------------------------------------------
%%% the score split.
%%%
%%% Prerequisite 1: `toplevel-score-handler`, `book-score-handler` and `bookpart-score-handler` are
%%% all parser variables, and all three must be wrapped or a score inside `\book` or `\bookpart`
%%% escapes the split. Prerequisite 2: a `\midi`-only score prints nothing, so the clone cannot
%%% reach the page and the count of MIDI files — with it the ordinals the performance trace counts —
%%% is unchanged.
%%% ------------------------------------------------------------------------------------------------

#(define (lf:interpret music)
   (lf:clear-length! music)
   (set! lf:wholes-per-minute-now lf:default-wholes-per-minute)
   (let* ((wrapped (event-chord-wrap! music))
          (slid (lf:glissando-pass! wrapped))
          (held (lf:fermata-pass! (lf:clear-length! slid))))
     (lf:clear-length! (lf:articulate (lf:clear-length! held)))))

#(define (lf:midi-definition? definition)
   (eq? 'midi (ly:output-def-lookup definition 'output-def-kind)))

#(define (lf:score-of music definitions header)
   (let ((score (ly:make-score music)))
     (for-each (lambda (definition) (ly:score-add-output-def! score definition)) definitions)
     (if (module? header) (ly:score-set-header! score header))
     score))

% Where a score was written, for a warning that has to name one.
#(define (lf:score-location score)
   (let* ((music (ly:score-music score))
          (origin (and (ly:music? music) (ly:music-property music 'origin))))
     (if (ly:input-location? origin)
         (let ((location (ly:input-file-line-char-column origin)))
           (format #f "~a:~a:~a" (car location) (cadr location) (caddr location)))
         "<unknown>")))

% The scores one score becomes. One, unchanged, when it has no `\midi` or is not a score at
% all; one interpreted in place when `\midi` is all it has; otherwise two — the score that draws,
% carrying the header and every output definition that is not `\midi`, and the `\midi`-only clone
% that sounds.
#(define (lf:split score)
   (if (not (ly:score? score))
       (list score)
       (let* ((definitions (ly:score-output-defs score))
              (midi (filter lf:midi-definition? definitions))
              (printed (remove lf:midi-definition? definitions))
              (music (ly:score-music score)))
         (cond
          ((or (null? midi) (not (ly:music? music))) (list score))
          ((null? printed)
           (list (lf:score-of (lf:interpret (ly:music-deep-copy music))
                              midi
                              (ly:score-header score))))
          (else
           (list (lf:score-of music printed (ly:score-header score))
                 (lf:score-of (lf:interpret (ly:music-deep-copy music)) midi #f)))))))

% Every interpretation of one score is wrapped in a `catch`. On any error the score is
% emitted exactly as written, with one warning naming it — no failure of the interpretation may
% fail a build that would otherwise have succeeded.
#(define (lf:split-safely score)
   (catch #t
     (lambda () (lf:split score))
     (lambda (key . arguments)
       (ly:warning
        (format #f "LilyForge: the expressive interpretation of the score at ~a failed (~a), \
so it was performed exactly as written"
                (catch #t (lambda () (lf:score-location score)) (lambda (k . a) "<unknown>"))
                key))
       (list score))))

#(define lf:previous-toplevel-score-handler toplevel-score-handler)
#(define lf:previous-book-score-handler book-score-handler)
#(define lf:previous-bookpart-score-handler bookpart-score-handler)

#(set! toplevel-score-handler
       (lambda (score)
         (for-each lf:previous-toplevel-score-handler (lf:split-safely score))))

#(set! book-score-handler
       (lambda (book score)
         (for-each (lambda (one) (lf:previous-book-score-handler book one))
                   (lf:split-safely score))))

#(set! bookpart-score-handler
       (lambda (bookpart score)
         (for-each (lambda (one) (lf:previous-bookpart-score-handler bookpart one))
                   (lf:split-safely score))))
