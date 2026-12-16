% SPDX-License-Identifier: GPL-3.0-or-later
%
% LilyForge's performance trace (ADR-0012 §6): the evidence score following is
% built from. Loaded into LilyPond's own Guile interpreter via `-dinclude-settings`, alongside or
% instead of `groblens`'s probe, and licensed GPL-3.0-or-later for the same reason the probe is
% (ADR-0010, this directory's README.md).
%
% What it does: a Scheme performer in every `Voice` of every MIDI translation listens to each
% `note-event` LilyPond performs and writes one line per event — the exact musical moment, grace
% part included; the key it sounds, after `\transposition`; the staff and voice context ids; and
% the event's source origin — to `<output name>.performance` beside the build's MIDI file, or to the
% file `LILYFORGE_PERFORMANCE_PATH` names.
%
% What it must never do: change what LilyPond writes. A performer runs only in MIDI translation, so
% layout never sees it, and it only listens, so the performance is untouched. The differential test
% in `crates/lilyplay/tests/performance.rs` compiles scores with and without this file and requires
% byte-identical MIDI on every supported LilyPond release.
%
% Survivability, as for the probe (ADR-0006): no path, an unwritable path, or any error while
% writing leaves the build exactly as it would have been, with no trace.
%
% The record format is versioned by the header line; `lilyplay::performance` reads it.
%
%   lilyforge-performance <TAB> 2
%   score <TAB> <ordinal>
%   note <TAB> <score> <TAB> <main num> <TAB> <main den> <TAB> <grace num> <TAB> <grace den>
%        <TAB> <key> <TAB> <staff id> <TAB> <voice id> <TAB> <line> <TAB> <char> <TAB> <file>
%   slide
%
% A `slide` record marks the `note` record just before it as a step of a glissando's run, which
% `lilyforge-expressive.ly` writes as a chromatic copy of the written note carrying the music
% property `lilyforge-slide`. Format 1 is format 2 without that record.
%
% `<line>` is 1-based; `<char>` is the 0-based character (not byte, not tab-expanded column) offset
% in that line; `<file>` is LilyPond's own spelling of the file, last so that it may contain anything
% but a tab or a newline. A context without an id writes `-`; an event without an origin writes
% `- - -`.

% The trace goes to `LILYFORGE_PERFORMANCE_PATH` when it is set, and otherwise beside the build's
% other output as `<output name>.performance` — LilyPond has already changed into the directory
% `-o` names by the time a note is performed, so the relative name lands next to `<stem>.midi`,
% where `lilybuild` confirms artifacts. The port is opened at the first note, not when this file is
% loaded, for that reason; a build that performs nothing writes no trace.
#(define lilyforge-performance-port-state 'unopened)

#(define (lilyforge-performance-port)
   (if (eq? lilyforge-performance-port-state 'unopened)
       (set! lilyforge-performance-port-state
             (catch #t
               (lambda ()
                 (let* ((path (or (getenv "LILYFORGE_PERFORMANCE_PATH")
                                  (string-append (ly:parser-output-name) ".performance")))
                        (port (open-output-file path)))
                   (display "lilyforge-performance\t2\n" port)
                   port))
               (lambda (key . args) #f))))
   lilyforge-performance-port-state)

% Each MIDI-producing score gets an ordinal in the order its first note is performed, which is the
% order LilyPond writes `stem.midi`, `stem-1.midi`, … — scores without `\midi` perform nothing and
% take no ordinal, exactly as they take no file.
#(define lilyforge-performance-scores '())

#(define (lilyforge-performance-score-ordinal score)
   (let ((known (assq score lilyforge-performance-scores)))
     (if known
         (cdr known)
         (let ((ordinal (length lilyforge-performance-scores)))
           (set! lilyforge-performance-scores
                 (acons score ordinal lilyforge-performance-scores))
           (format (lilyforge-performance-port) "score\t~a\n" ordinal)
           ordinal))))

#(define (lilyforge-performance-id context)
   (let ((id (and context (ly:context-id context))))
     (if (and (string? id) (not (string-null? id)))
         (string-map (lambda (c) (if (or (char=? c #\tab) (char=? c #\newline)) #\space c)) id)
         "-")))

#(define (lilyforge-performance-write context event)
   (let* ((port (lilyforge-performance-port))
          (moment (ly:context-current-moment context))
          (main (ly:moment-main moment))
          (grace (ly:moment-grace moment))
          (pitch (ly:event-property event 'pitch))
          (transposition (ly:context-property context 'instrumentTransposition))
          (sounding (if (ly:pitch? transposition)
                        (ly:pitch-transpose pitch transposition)
                        pitch))
          (origin (ly:event-property event 'origin))
          (score (ly:context-find context 'Score)))
     (if (ly:pitch? pitch)
         (begin
           (format port "note\t~a\t~a\t~a\t~a\t~a\t~a\t~a\t~a\t~a\n"
                  (lilyforge-performance-score-ordinal score)
                  (numerator main) (denominator main)
                  (numerator grace) (denominator grace)
                  (+ 60 (ly:pitch-semitones sounding))
                  (lilyforge-performance-id (ly:context-find context 'Staff))
                  (lilyforge-performance-id context)
                  (if (ly:input-location? origin)
                      (let ((location (ly:input-file-line-char-column origin)))
                        (format #f "~a\t~a\t~a"
                                (cadr location) (caddr location) (car location)))
                      "-\t-\t-"))
           ;; Only after the note it marks, so that a reader attaches it to that note.
           (if (eq? #t (ly:event-property event 'lilyforge-slide))
               (display "slide\n" port))))))

#(define (lilyforge-performance-performer context)
   (make-performer
    (listeners
     ((note-event performer event)
      (if (lilyforge-performance-port)
          (catch #t
            (lambda () (lilyforge-performance-write context event))
            (lambda (key . args) #f)))))))

\midi {
  \context {
    \Voice
    \consists #lilyforge-performance-performer
  }
}
