# Sims 4 Content Manager

Portable Windows-Anwendung (GUI + CLI) zum Suchen, Herunterladen und Verwalten von
Sims-4-Galerie-Inhalten als Tray-Dateien – ohne EA App und ohne Galerie-Login.
Lots, Haushalte und Räume werden aus Galerie-Metadaten und den EA-Payloads
clientseitig als Tray-Dateien rekonstruiert.

- **[Fachkonzept](docs/FACHKONZEPT.md)** – Zielbild, Anforderungen, Architektur, UI,
  Store/Pack-Unterstützung, Fehler-/Drift-Erkennung, Teststrategie.
- **[reference/](reference/)** – JS-Prototyp (`download.mjs`) und Protobuf-Schema
  (`bundle.min.json`) als Referenz/Orakel für die Rust-Portierung.
- **[spike/](spike/)** – UI-Spike (Slint vs. egui) mit Messwerten; Entscheidung: Slint.

## Screenshots

Screenshots aus der Windows-Test-VM (Beispielinhalte/Testdaten):

![Galerie: Suche nach „Weihnachten“ mit Ergebnissen](docs/screenshots/galerie.png)

*Galerie – Suche, Filter und Ergebnis-Karten; bei größerem Fenster werden mehr Karten pro Zeile angezeigt.*

![Meine Sachen: installierte Inhalte verwalten](docs/screenshots/meine-sachen.png)

*Meine Sachen – installierte Tray-Inhalte mit Suche, Auswahl, Backup und Verlauf.*

![Mods verwalten: aktive, deaktivierte und geprüfte Mods](docs/screenshots/mods.png)

*Mods – lokaler Mod-Ordner mit Status, Prüfung und „zuerst gesehen“-Zeitpunkten.*

## Funktionen

- **Galerie durchsuchen** (`drop-api.ea.com`): beim Start werden sofort aktuelle
  Galerie-Inhalte geladen; danach Suchbegriff, Typ, Sortierung, Pack-Filter, Hashtag/Ersteller
  oder Galerie-Link. Das Detail-Popup zeigt alle Vorschaubilder als durchblätterbare
  Galerie (Pfeile, Klick auf Vorschaubild, Thumbnail-Leiste).
- **Installieren**: Einzel-Download oder Stapel; Tray-Dateien bitgleich zur Referenz,
  inklusive Vorschau-Thumbnail, Paket-Warnung bei fehlenden Erweiterungen und
  Installationshistorie.
- **Meine Sachen**: eine Liste aller Tray-Inhalte (auch fremde, gekennzeichnet),
  Suche/Filter, Löschen in den Papierkorb (oder endgültig), Mehrfachauswahl.
- **Backup & Restore**: ZIP-Export (alles oder Auswahl) und ZIP-/Ordner-Import.
- **Prüfung**: defekte Einträge finden, Duplikate/verwaiste Dateien erkennen,
  Verlauf anzeigen/exportieren.
- **Store**: Pack-Katalog und Pack-Status (EP/GP/SP/Kits; erkannt im aktuellen
  EA-Layout `Delta/<CODE>`, alte `<Spiel>/<CODE>`- und `Game/Bin/Packs`-Layouts
  bleiben unterstützt). Packs aus der kostenlosen EA-Basisinstallation per
  „📦 Packs aus EA-App übernehmen“ nach `<Spiel>/Delta/<CODE>` kopieren (mit ZIP-Backup,
  kein Manifest nötig). Optional weiterhin experimenteller Manifest-Download
  (`data/packs/<CODE>.json` oder `--manifest`).
- **Spielversion**: erkennt Installation und liest die Version aus der Spiel-Binary
  (Anzeige, keine Blockade). Fehlt das Spiel, läuft der Galerie-Modus vollständig.
- **Spielstart**: Ist die Sims-4-EXE auffindbar, erscheint oben rechts ein Play-Button,
  der das Spiel direkt startet – ohne zusätzliches Konsolenfenster.
- **Mods**: lokaler Mod-Manager für den Mods-Ordner – rekursiver Scan von
  `.package`/`.ts4script` (Größe, Datum, SHA-256, DBPF-/ZIP-Headerprüfung),
  Duplikate und Namenskonflikte, Warnungen (zu tiefe Skripte, unbekannte Endungen),
  Aktivieren/Deaktivieren per `.disabled`, Löschen in den Papierkorb. Mod-Downloads
  sind bewusst nicht eingebaut, da keine legalen/offiziellen Quellen hinterlegt sind.
- **Fehlerprotokolle**: liest lokal `lastException*`, `lastUIException*`,
  `lastCrash*` und `GameLogs`/`Logs`, zeigt Fehlerkern/Stacktrace, verdächtige
  installierte Mods und fehlende referenzierte Dateien. Im Detail-Popup werden lange
  Meldungen vollständig scrollbar angezeigt und können per „Details kopieren“ in die
  Zwischenablage übernommen werden. Rein lokal, keine Diagnosegarantie.
- **Zeitverlauf**: installierte/gelöschte/importierte Inhalte und Packs, erstmaliges
  Sehen von Mods, Aktivieren/Deaktivieren/Ändern/Entfernen sowie Fehlerereignisse
  (dedupliziert mit letztem Auftreten). In Mod- und Fehlerlisten werden passende
  „Kurz zuvor“-Hinweise (14 Tage für Mods, 3 Tage für Installationen/Packs) eingeblendet,
  um Rückschlüsse auf Mod-/Pack-Probleme zu ziehen.
- **Pfade & Ordner**: erkennt deutsche und englische Ordnernamen („Die Sims 4“
  und „The Sims 4“) für Spiel, Dokumente, Tray und Mods; Pfade werden in der
  Oberfläche und in `settings.json` einheitlich mit Backslashes gespeichert
  (Eingaben mit `/` werden normalisiert). Die Oberfläche bleibt auch bei
  Windows-Dark-Mode hell und lesbar.
- **Fenster**: mindestens 1000×700, frei größer ziehbar; die Galerie zeigt dann
  automatisch 4 (ab 1250 px) bzw. 5 (ab 1600 px) Karten pro Zeile.
- **Selbstdiagnose**: `--selftest` prüft alle EA-Schnittstellen (Canary/Drift-Erkennung).
- **Auto-Update**: stiller Check 1×/Tag gegen die GitHub-Release-Seite (Web-Weiterleitung,
  ohne API-Ratenlimit); neue Versionen zeigen Changelog und einen Link zum Repository.
  „Update installieren“ lädt das Release-ZIP, tauscht die laufende EXE nach dem Beenden
  über ein temporäres Skript aus und startet die neue Version; portable Ordner und
  umbenannte EXE-Namen werden unterstützt. Scheitert der Austausch, bleibt die alte
  Version erhalten. Zusätzlich Button „Nach Updates suchen“ in den Einstellungen.

## Benutzung (Windows)

Die Release-EXE ist portabel (keine Runtime, kein WebView, Software-Rendering).

1. `Sims4ContentManager.exe` starten.
2. In der Galerie suchen oder einen Galerie-Link einfügen und „Herunterladen“ klicken.
3. In Sims 4: Galerie → Meine Bibliothek.
4. Weitere Reiter: **Meine Sachen** (Verwalten, Backup, Verlauf), **Store**,
   **Mods** (lokaler Mod-Ordner) und **Fehler** (lokale Spielprotokolle).

Bei einem Absturz schreibt der Panic-Logger Datei, Zeile und Meldung nach
`logs\sims4cm.log` (neben der EXE, falls beschreibbar, sonst `%APPDATA%\Sims4ContentManager\logs`).

Tray-Pfad: `Dokumente\Electronic Arts\Die Sims 4\Tray` bzw.
`The Sims 4\Tray` (wird automatisch erkannt, inkl. OneDrive und deutscher
Ordnernamen; in den Einstellungen änderbar).

## CLI

`sims4cm.exe` bietet dieselben Kernfunktionen für Skripte/Diagnose:

```text
sims4cm.exe search "Weihnachten" --locale de
sims4cm.exe download "<Link oder Slug>"
sims4cm.exe list
sims4cm.exe delete <key> [--permanent]
sims4cm.exe backup --out backup.zip [keys...]
sims4cm.exe import-zip backup.zip
sims4cm.exe validate <key>
sims4cm.exe duplicates
sims4cm.exe history
sims4cm.exe game
sims4cm.exe store
sims4cm.exe store --json
sims4cm.exe packs-import --source "C:\Program Files\EA Games\The Sims 4" --game "D:\Spiel" [EP01 GP05 ...]
sims4cm.exe pack-install EP01 --manifest EP01.json
sims4cm.exe doctor
sims4cm.exe --selftest --json
```

Globale Optionen: `--tray-dir`, `--json`, `--locale`, `--selftest`.

## Bauen

Voraussetzungen: Rust (stable), für den Windows-Cross-Build mingw-w64
(z. B. `nix develop` im Repo).

```bash
cargo test --workspace
cargo build --release --target x86_64-pc-windows-gnu -p sims4cm-ui -p sims4cm-cli
```

Release-Profile: `opt-level = "z"`, LTO, `strip` → UI-EXE ca. 12 MB,
CLI ca. 4 MB, ZIP ca. 8 MB.

## Reverse-engineerte Endpunkte (Stand 12/2026)

- Suche: `GET https://drop-api.ea.com/ugx/the-sims-4/list-items?locale=de&search=<q>`
- Filter: `GET https://drop-api.ea.com/ugx/the-sims-4/filters?locale=de`
- Detail: `GET https://drop-api.ea.com/ugx/the-sims-4/item/{urlenc(slug)}`
- Tray-Metadaten: `GET https://thesims-api.ea.com/api/gallery/v1/sims/{urlenc(slug)}`
  (bei HTTP 503/Fehler Fallback auf die Drop-Detail-API und Konvertierung ins Tray-Format)
- Payload: `GET http://sims4cdn.ea.com/content-prod.ts4/prod/{folder}/{GUID}.dat`
- Thumbnails: `https://athena.thesims.com/v2/images/{type-1}/{folder}/{GUID}/{NN}.jpg`

Details, Formate und Regeln: siehe `docs/FACHKONZEPT.md` §6 und `reference/download.mjs`.

## Hinweis / Disclaimer

Dieses Projekt ist ein inoffizielles Fan-/Reverse-Engineering-Werkzeug und steht in
keiner Verbindung zu Electronic Arts oder Maxis. „The Sims 4“ ist eine Marke von
Electronic Arts. Nutzung auf eigene Verantwortung; keine Gewähr für Kompatibilität
mit Spiel-Updates oder lokalen Spielinstallationen. Nicht-kommerziell, persönliche Nutzung.

## Lizenz

MIT – siehe [LICENSE](LICENSE).
