# Instrument Sans

The GUI's interface font (gui-design D6, D59), embedded by `src/gui/text.rs`.

- Source: `ofl/instrumentsans/InstrumentSans[wdth,wght].ttf` in
  [google/fonts](https://github.com/google/fonts) (upstream commit
  `7fa22308a3d0c94ee2b3cd537a1196b65db34a3e` of
  [Instrument/instrument-sans](https://github.com/Instrument/instrument-sans)).
- Licence: SIL Open Font License 1.1, in `OFL.txt`. It names no Reserved Font
  Name, so instances keep the family name.
- The two files are static instances at width 100, weights 400 and 500
  (gui-design D46): `rusty_font` reads static outlines only.

Made with fontTools 4.68:

```
fonttools varLib.instancer "InstrumentSans[wdth,wght].ttf" wght=400 wdth=100 --update-name-table -o InstrumentSans-Regular.ttf
fonttools varLib.instancer "InstrumentSans[wdth,wght].ttf" wght=500 wdth=100 --update-name-table -o InstrumentSans-Medium.ttf
```

## Italic (card #2001, D1277)

`InstrumentSans-Italic.ttf`: the same OFL family's italic, a static instance
at width 100, weight 400, from `InstrumentSans-Italic[wdth,wght].ttf` in
[google/fonts](https://github.com/google/fonts) `ofl/instrumentsans`.
Licence as above (`OFL.txt`). 70,412 bytes.

```
fonttools varLib.instancer "InstrumentSans-Italic[wdth,wght].ttf" wght=400 wdth=100 --update-name-table -o InstrumentSans-Italic.ttf
```

## Monospace (card #2001, D6, D1277)

`JetBrainsMono-Regular.ttf`: JetBrains Mono Regular, the terminal text family
(gui-design D6), a new third-party asset here. Source:
`fonts/ttf/JetBrainsMono-Regular.ttf` in
[JetBrains/JetBrainsMono](https://github.com/JetBrains/JetBrainsMono).
Licence: SIL OFL 1.1, in `OFL-JetBrainsMono.txt`. Subset to Basic Latin,
Latin-1 and Latin Extended-A, general punctuation, arrows, box drawing and
block elements, without hinting or layout tables (`rusty_font` reads outlines
and advances only): 37,048 bytes of the original 270,224.

```
pyftsubset JetBrainsMono-Regular.ttf --unicodes="U+0020-007E,U+00A0-017F,U+2010-2027,U+2030-203A,U+2190-21FF,U+2500-259F" --layout-features="" --no-hinting --desubroutinize --notdef-outline --output-file=JetBrainsMono-Regular.ttf
```

Embedding both adds 107,460 bytes to a binary that calls `UiText::embedded`.
