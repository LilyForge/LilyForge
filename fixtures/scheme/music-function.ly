\version "2.24.0"
double =
#(define-music-function (note) (ly:music?)
   #{ $note $note #})
{ \double c4 \double d8 }
