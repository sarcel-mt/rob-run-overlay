# Overlay für ROB RUN

[English](README.md) · **[⬇ Neueste Version herunterladen](../../releases/latest)**

Färbt im offenen Inventar alle Items grün, die in ein Set für den Collection Table gehören. Alles andere bleibt ohne Farbe.

![Ein Tresor in ROB RUN, alle Items für den Collection Table sind grün markiert](docs/inventory.de.png)

## Benutzen

1. `ROB-RUN-Overlay.exe` [herunterladen](../../releases/latest) und starten. Windows warnt vielleicht, weil die Datei nicht signiert ist. Läuft noch eine ältere Version, wird sie automatisch ersetzt.
2. Im Spiel das Inventar, eine Kiste oder den Hehler öffnen. Die Farben erscheinen von selbst, meistens in wenigen Zehntelsekunden.
3. Oben im Bild steht, was der Scan gerade macht. Fehlt etwas, F10 drücken: Dann wird alles noch einmal von vorn gescannt.

| Taste | Wirkung |
|---|---|
| F6 | Grüne Tisch-Items an/aus |
| F10 | Scan neu starten |
| F9 | Fenster des Overlays zeigen/ausblenden |

ROB RUN sollte im randlosen Fenster laufen. Die Sprache des Spiels ist egal.

## Das Fenster (F9)

<img src="docs/window.de.png" width="440" alt="Das Fenster des Overlays">

- Oben steht, was das Overlay gerade macht. Daneben startet „Neu scannen“ den Scan von vorn, wie F10.
- Taste ändern: Zeile anklicken und eine Taste von F1 bis F12 drücken, Esc bricht ab. Ist die Taste schon für etwas anderes da, tauschen die beiden. Steht „ist belegt“ in Orange da, benutzt ein anderes Programm die Taste, dann nimm eine andere.
- Die drei Schalter wirken sofort und bleiben gespeichert.
- Sprache: Deutsch oder Englisch, umschalten geht jederzeit. Beim ersten Start richtet sie sich nach Windows.
- „Ausblenden“ und das X lassen das Overlay weiterlaufen. „Overlay beenden“ macht es ganz aus.

## Was oben im Bild steht

| Anzeige | Bedeutung |
|---|---|
| Gelber Punkt, „Scannt …“ | Die Suche läuft noch |
| Grüner Punkt, „Fertig: 26 Tisch-Items“ | So viele Items sind grün markiert |
| „…, 2 unklar“ | Zwei Items passen zu keinem Icon sicher. Sie bleiben ohne Farbe |
| Roter Punkt, „Kein Inventar erkannt“ | Der Mauszeiger ist zu sehen, aber kein Inventar |

Waffen und andere Dinge über mehr als 2x2 Felder zählen nicht als unklar, der Tisch braucht sie nie. Verdeckt ein Tooltip Items, zählen die solange nicht mit. Im Fenster (F9) lässt sich die Anzeige abschalten.

## Es erscheinen keine Farben?

- Steht im Fenster „Ausgeschaltet“, einmal F6 drücken.
- Oben steht „Kein Inventar erkannt“, obwohl eins offen ist? F10 drücken.
- Oben steht gar nichts? Dann merkt das Tool nicht, dass ein Menü offen ist. Mit F9 das Fenster öffnen und „Nur suchen, wenn der Mauszeiger zu sehen ist“ ausschalten.
- Hilft das nicht oder bleibt ein Item für den Tisch ohne Farbe? Dann schick in einem [Issue](../../issues) einen Screenshot vom ganzen Spielbild. Spielernamen und Chat vorher verdecken.

## Bann-Risiko

**Benutzung auf eigene Gefahr.** ROB RUN nutzt Easy Anti-Cheat, und dieses Overlay ist nicht offiziell erlaubt. Kefir schreibt, dass Overlays mit unfairem Vorteil zum Bann führen können, auch ohne das Spiel zu verändern. Ausdrücklich geduldet ist nur [Crosshair X](https://kefirgames.helpshift.com/hc/en/14-rob-run/faq/1408-can-i-use-crosshair-x/).

Das Tool macht nur Screenshots vom Spielfenster und zeichnet darüber. Es liest keinen Spielspeicher, ändert keine Spieldateien, drückt keine Tasten und versteckt sich nicht vor dem Anti-Cheat. Die Farben sind auf Streams und Aufnahmen gut zu sehen, mit F6 sind sie sofort weg.

## Datenstand

27.12.2026, aus Community-Quellen. Kommen mit einem Spiel-Update neue Sets dazu, gehören sie in `src/daten.rs`.

- Sets: games.gg, powerupgaming.co.uk (beide stimmen bei allen 34 Sets überein)
- Icons und ihre Größe im Inventar: robrun.info, robrun-wiki.com. In der exe stecken nur stark verkleinerte Vergleichsbilder (`src/icons.bin`).
- Fünf Items zeichnet das Spiel anders als die Icons im Netz: CollectiToy #3, CollectiToy x TA und seit Ende Dezember 2026 auch Medications, Car Parts und Carabiner Set. Das Carabiner Set sieht außerdem je nach Stückzahl anders aus. Die Vergleichsbilder sind aus eigenen Screenshots ausgeschnitten und liegen im Ordner `vorlagen`.

## Selbst bauen

Du brauchst [Rust](https://rustup.rs) unter Windows.

```
cargo build --release
cargo test
```

Erkennung an einem Screenshot prüfen, ohne das Spiel zu starten:

```
rob-run-overlay.exe --inventar screenshot.png --aus ergebnis.bmp
```

Zeigt das Bild nur einen Ausschnitt, gehört die Größe des ganzen Spielfensters dazu, zum Beispiel `--spiel 1920x1080`.

## Rechtliches

Inoffizielles Fanprojekt, es hat nichts mit Kefir zu tun. ROB RUN, der Name und die Grafiken gehören ihren Eigentümern. Die [MIT-Lizenz](LICENSE) gilt nur für den Code, nicht für die Spielgrafiken in `src/icons.bin`, `vorlagen` und `docs`.
