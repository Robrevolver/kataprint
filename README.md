# Kataprint

Etiketten auf dem Katasymbol T50M Pro drucken: Zeilen tippen und gestalten, Quer- oder Hochformat wählen, drucken. Eine einzige EXE für Windows, per USB, ohne Treiber, Konto oder Internet.

**[Kataprint für Windows herunterladen](https://github.com/Robrevolver/kataprint/releases/latest)** – ZIP entpacken, `kataprint.exe` starten. Die EXE ist nicht signiert, Windows kann beim ersten Start warnen.

![Kataprint mit einem Beispieletikett](docs/kataprint.png)

> **In English:** Kataprint is a small Windows program for printing labels on the Katasymbol T50M Pro over USB, with no driver, account or internet connection. Each line has its own font, size and alignment. The user interface is in German only. Unofficial project, not affiliated with the manufacturer. Tested only with a T50M Pro and 50 × 80 mm labels. [Download the latest version](https://github.com/Robrevolver/kataprint/releases/latest) or build it with `cargo build --release`.

**Inoffizielles Projekt**, ohne Verbindung zum Hersteller des Druckers. Ausprobiert nur mit dem T50M Pro und Etiketten 50 × 80 mm, Nutzung auf eigene Gefahr.

**Stand:** 28.12.2026, Version 0.1.0 veröffentlicht. Zeilen einzeln gestaltbar, Optik im Stil des frühen Macintosh, Zierlinie und Zierzeichen, acht Zeilen. Automatische Tests bestanden. Die erste Version ist mit dem T50M Pro und Etiketten 50 × 80 mm ausprobiert, die Zeilengestaltung noch nicht gedruckt.

## Bedienung

`kataprint.exe` starten. Der Drucker muss an und per USB verbunden sein, die Herstellersoftware und die Web-App müssen geschlossen sein.

- **Acht Zeilen:** Jede Zeile hat eigene Schrift, Größe, Fett/Kursiv und Ausrichtung. Gestaltet wird die angeklickte Zeile, „Für alle Zeilen übernehmen“ überträgt sie.
- **Umbruch** nur mit Enter, nie von selbst. Rücktaste am Zeilenanfang verbindet zwei Zeilen. Leere Zeilen zwischen beschriebenen geben Abstand, davor und danach zählen sie nicht.
- **Zierzeichen:** Auswahl mit Sternen, Ranken und Symbolen, wird am Cursor eingefügt.
- **Größe automatisch:** so groß, wie das Etikett es zulässt. Alle automatischen Zeilen sind gleich groß, Zeilen mit fester Größe behalten ihre.
- **Quer- und Hochformat** per Knopf oder Strg+D. Alles ordnet sich neu an.
- **Schriften:** alle in Windows installierten, mit Suche und Vorschau, zuletzt gedruckte zuerst.
- **Dazu:** ein Bild (öffnen, ins Fenster ziehen oder Strg+V) oder ein QR-Code. Steht im Querformat links vom Text, im Hochformat darüber.
- **Zierlinie:** feiner Rahmen mit runden Ecken und rundum gleichem Abstand zum Etikettenrand, per Häkchen an und aus. Der Inhalt rückt dafür nach innen.
- **Strg+Enter** druckt. Danach ist die erste Zeile markiert: lostippen beginnt das nächste Etikett.
- **Zuletzt gedruckt:** anklicken zum Übernehmen, Rechtsklick zum Entfernen.
- Die Etikettengröße meldet die eingelegte Rolle.
- **Fenster:** Schließfeld links, Vergrößern rechts, Doppelklick auf die Titelleiste minimiert.

Einstellungen, Verlauf und Bilder liegen unter `%APPDATA%\kataprint`.

## Bauen

```
cargo test
cargo build --release
```

Die fertige Datei ist `target\release\kataprint.exe` (statisch gelinkt). Eine Kopie liegt als `kataprint.exe` im Projektordner, sie ist nicht im Repo. `kataprint.exe --demo` zeigt die Oberfläche ohne Drucker und mit eigenen Einstellungen.

## Technik

Rust, egui/eframe 0.38, cosmic-text für den Textsatz, hidapi für USB.

| Datei | Inhalt |
|---|---|
| `src/main.rs` | Oberfläche |
| `src/theme.rs` | Macintosh-Optik und eigene Titelleiste |
| `src/render.rs` | Setzt Text, Bild und QR-Code auf das Etikett |
| `src/protocol.rs` | Druckdaten: Drehung, Puffer, Kompression |
| `src/printer.rs` | USB-Verbindung, Status, Ablauf eines Auftrags |
| `src/label.rs`, `assets/etiketten.csv` | Maße und Druckrichtung der bekannten Rollen |
| `src/store.rs` | Einstellungen, Verlauf, Bilder |

Das Druckprotokoll stammt aus [supvan-katasymbol-printer-web-ui](https://github.com/khromov/supvan-katasymbol-printer-web-ui) (MIT, siehe `LIZENZHINWEISE.md`). Ein Test vergleicht die Druckpuffer Byte für Byte mit deren Prüfwerten.

Bewusst weggelassen: freies Verschieben von Elementen, Bluetooth, andere Druckermodelle.

## Lizenz

MIT, siehe `LICENSE`. Übernommene Teile und ihre Lizenzen stehen in `LIZENZHINWEISE.md`.

## Offene Punkte

- Etikett mit unterschiedlich gestalteten Zeilen drucken und prüfen.
- Feste Wartezeiten beim Drucken (rund 0,8 s je Auftrag) sind aus der Web-App übernommen. Kürzen schrittweise und mit Probedrucken.
