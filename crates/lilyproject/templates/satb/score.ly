\version "2.24.0"

\header {
  title = "{{title}}"
  composer = "{{composer}}"
  tagline = ##f
}

sopranoMusic = \relative c'' { \clef treble \time 4/4 c4 d e f | }
altoMusic    = \relative g' { \clef treble \time 4/4 g4 f e d | }
tenorMusic   = \relative c' { \clef "treble_8" \time 4/4 e4 f g a | }
bassMusic    = \relative c  { \clef bass \time 4/4 c4 b a g | }

verseOne = \lyricmode { One two three four }

pianoUpper = \relative c' { \clef treble \time 4/4 <c e g>4 <d f a> <e g c> <f a c> | }
pianoLower = \relative c  { \clef bass \time 4/4 c4 d e f | }

\score {
  <<
    \new ChoirStaff <<
      \new Staff = "sopranoAlto" <<
        \new Voice = "soprano" { \voiceOne \sopranoMusic }
        \new Voice = "alto" { \voiceTwo \altoMusic }
      >>
      \new Lyrics \lyricsto "soprano" \verseOne
      \new Staff = "tenorBass" <<
        \new Voice = "tenor" { \voiceOne \tenorMusic }
        \new Voice = "bass" { \voiceTwo \bassMusic }
      >>
    >>
    \new PianoStaff <<
      \new Staff \pianoUpper
      \new Staff \pianoLower
    >>
  >>
  \layout { }
}
