\version "2.24.0"
\language "nederlands"

global = {
  \key c \major
  \time 4/4
}

% Trumpet in B♭
% Written pitch: a written c' sounds bes (\transposition bes).
trumpetBbMusic = \relative c'' {
  \clef treble
  \transpose bes c' \global
  R1
}

% Tenor Saxophone
% Written pitch: a written c' sounds bes, (\transposition bes,).
tenorSaxMusic = \relative c'' {
  \clef treble
  \transpose bes, c' \global
  R1
}

% Guitar
guitarMusic = \relative c' {
  \global
  R1
}

% Bass Guitar
bassGuitarMusic = \relative c, {
  \global
  R1
}

% Drums
drumsMusic = \drummode {
  \global
  R1
}
