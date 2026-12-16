\version "2.24.0"
\language "english"

\header {
  title = "Motet"
  composer = "Anon."
  tagline = ##f
}

\paper {
  #(set-paper-size "a4")
  indent = 21\mm
  short-indent = 11\mm
}

global = {
  \key d \minor
  \time 6/8
}

% Chime
organIntroMusic = \drummode {
  \global
  R2.
}

% Soprano
sopranoOneMusic = {
  \clef treble
  \global
  R2.
}

sopranoOneLyrics = \lyricmode {
}

sopranoTwoMusic = {
  \clef treble
  \global
  R2.
}

sopranoTwoLyrics = \lyricmode {
}

% Alto
altoMusic = {
  \clef treble
  \global
  R2.
}

altoLyrics = \lyricmode {
}

% Tenor
tenorMusic = {
  \clef "treble_8"
  \global
  R2.
}

tenorLyrics = \lyricmode {
}

% Bass
bassMusic = {
  \clef bass
  \global
  R2.
}

% Organ
organUpperMusic = {
  \clef treble
  \global
  R2.
}

organLowerMusic = {
  \clef bass
  \global
  R2.
}

organPedalMusic = {
  \clef bass
  \global
  R2.
}

\score {
  <<
    \new DrumStaff = "organ-intro" \with {
      instrumentName = "Chime"
      drumStyleTable = #percussion-style
      \override StaffSymbol.line-count = #1
    } \organIntroMusic
    \new ChoirStaff = "choir" \with {
      instrumentName = "Choir"
    } <<
      \new Staff = "soprano-1" \with {
        instrumentName = "Soprano 1"
        shortInstrumentName = "S. 1"
      } \new Voice = "soprano-1" \sopranoOneMusic
      \new Lyrics \lyricsto "soprano-1" \sopranoOneLyrics
      \new Staff = "soprano-2" \with {
        instrumentName = "Soprano 2"
        shortInstrumentName = "S. 2"
      } \new Voice = "soprano-2" \sopranoTwoMusic
      \new Lyrics \lyricsto "soprano-2" \sopranoTwoLyrics
      \new Staff = "alto" \with {
        instrumentName = "Alto"
        shortInstrumentName = "A."
      } \new Voice = "alto" \altoMusic
      \new Lyrics \lyricsto "alto" \altoLyrics
      \new Staff = "tenor" \with {
        instrumentName = "Tenor"
        shortInstrumentName = "T."
      } \new Voice = "tenor" \tenorMusic
      \new Lyrics \lyricsto "tenor" \tenorLyrics
      \new Staff = "bass" \with {
        instrumentName = "Bass"
        shortInstrumentName = "B."
      } \new Voice = "bass" \bassMusic
    >>
    <<
      \new PianoStaff = "organ" \with {
        instrumentName = "Organ"
        shortInstrumentName = "Org."
        midiInstrument = "church organ"
      } <<
        \new Staff = "organ-upper" \organUpperMusic
        \new Staff = "organ-lower" \organLowerMusic
      >>
      \new Staff = "organ-pedal" \with {
        midiInstrument = "church organ"
      } \organPedalMusic
    >>
  >>
  \layout { }
}
