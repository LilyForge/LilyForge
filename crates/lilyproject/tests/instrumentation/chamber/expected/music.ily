\version "2.24.0"
\language "italiano"

global = {
  \key mib \major
  \time 3/4
}

% Clarinet in A
% Written pitch: a written do' sounds la (\transposition la).
% Doubles Clarinet in B♭.
clarinetMusic = \fixed do'' {
  \clef treble
  \transpose la do' \global
  R2.
}

% Horn in F
% Written pitch: a written do' sounds fa (\transposition fa).
hornMusic = \fixed do'' {
  \clef treble
  \transpose fa do' \global
  R2.
}

% Piano
pianoUpperMusic = \fixed do'' {
  \clef treble
  \global
  R2.
}

pianoLowerMusic = \fixed do {
  \clef bass
  \global
  R2.
}
