# Fachkonzept: Sims 4 Content Manager

| | |
|---|---|
| Produktname | **Sims 4 Content Manager** (Beschluss m00368) |
| Version | 0.3 (umgesetzt in 0.2.4) |
| Datum | 2026-12-21 |
| Status | Umgesetzt; dieses Dokument beschreibt den Stand von Release 0.2.4 |
| Zielplattform | Windows 10/11 x64, portabel, **Rust** (eine kleine EXE, keine Runtime) |
| Eingangsartefakt | `download.mjs` (CLI-Prototyp, RE-Ergebnisse) |

---

## 1. Vision

Ein portables Windows-Programm, mit dem man **alles, was die Web-Galerie der Sims 4**
(`https://www.ea.com/de/games/the-sims/the-sims-4/gallery`) anbietet, mit **einem Klick**
herunterladen und ins Spiel bekommt – ohne EA-Login, ohne Launcher, ohne Konfiguration.
Zusätzlich verwaltet es die installierten Tray-Inhalte (installieren, anzeigen, löschen,
sichern) und bindet – soweit technisch möglich – den Store
(`https://www.ea.com/de/games/the-sims/the-sims-4/store`) ein, inklusive des experimentellen,
kostenlosen Imports aller Packs aus der kostenlosen EA-Basisinstallation (`Delta/<CODE>`) und optionalen manifestbasierten Downloads.

**Leitbild:** „Oma öffnet die EXE, tippt einen Namen ein, drückt einen großen Knopf, startet
Sims 4, und das Grundstück ist in ihrer Bibliothek.“

**Vorschaubilder sind Pflicht:** Jeder Galerie- und Store-Artikel wird mit seinen Vorschaubildern
geladen und angezeigt (Karten in Suche/Entdecken, Detailansicht, „Meine Sachen“). Bilder werden
lokal gecacht, damit Listen auch offline/bei langsamer Verbindung sofort Bilder zeigen; fehlende
Bilder fallen auf ein Platzhalterbild zurück.

Das vorhandene Node-Skript (`download.mjs`) ist nur **ein Baustein** (Referenz-Implementierung
des Gallery-Resolvers und Tray-Builders). Das Gesamtprogramm besteht aus mehreren Modulen
(siehe §7).

---

## 2. Zielgruppe & Personas

| Persona | Beschreibung | Anforderungen |
|---|---|---|
| **Oma (Primär)** | Spielt Sims 4, versteht wenig Technik, nutzt eine lokale Spielinstallation auf einem normalen Windows-PC. | Null-Konfiguration, riesige Schaltflächen, ein Fenster, deutsche Sprache, keine Fachbegriffe, keine Login-Daten, keine Pfad-Auswahl nötig. |
| **Power-User (Sekundär)** | Kennt die Galerie, lädt viele Lots/Haushalte, will Hashtags abgraben, Duplikate vermeiden, Tray aufräumen, Packs prüfen. | Suche mit Filtern, Batch-Queue, Sammlungen/Hashtag-Download, Historie, Tray-Manager, Export/Import. |
| **RE-/Store-Nutzer (Tertiär)** | Will Store-Packs kostenlos bekommen. | Store-Katalog, Pack-Status, Import aus der kostenlosen EA-Basisinstallation, experimenteller Manifest-Download, klare Warnhinweise. |

---

## 3. Abgrenzung / Nicht-Ziele

- Kein EA-Account-Zwang, kein Online-Store-Kaufprozess (Kauf-Links öffnen Browser).
- Kein Eingriff in die Spiel-EXE, keine Verteilung von Spielkopien, keine Spiel-Dateien werden verändert
  (Ausnahme: optionaler Pack-Downloader, §6.3, schreibt in das Spielverzeichnis).
- Keine eigene Server-Infrastruktur; alles läuft clientseitig.
- Kein Support für macOS/Linux (nur Windows), keine Mobile-App.
- Kein In-Game-Overlay; lokaler Mod-Manager (Scannen, Aktivieren/Deaktivieren, Duplikate, Papierkorb) und lokale Fehlerprotokoll-Auswertung sind vorhanden. Keine Mod-Downloads.

---

## 4. Begriffe

| Begriff | Bedeutung |
|---|---|
| **Galerie** | EA-Webseite mit von Nutzern hochgeladenen Lots, Haushalten und Räumen. |
| **Store** | EA-Seite mit kostenpflichtigen Packs (EP/GP/SP/Kits) und kostenlosen Inhalten. |
| **Item** | Eintrag der Galerie (Typ `lot`, `household`, `room`); identifiziert durch einen Base64-Slug. |
| **Tray** | Ordner `Dokumente\Electronic Arts\The Sims 4\Tray` mit den Tray-Dateien, die das Spiel in „Meine Bibliothek“ anzeigt. |
| **Tray-Paket** | Die zu einem Item gehörenden Dateien: `.trayitem` (Metadaten), Payload (`.blueprint`/`.householdbinary`/`.room`), Vorschaubilder (`.bpi`/`.rmi`). |
| **Installieren** | Tray-Paket nach `Tray` schreiben. |
| **Deinstallieren** | Die zu einem verwalteten Item gehörenden Tray-Dateien wieder entfernen. |
| **Pack** | Erweiterungspack (EP), Gameplay-Pack (GP), Stuff-Pack (SP) oder Kit; identifiziert durch `packCode` (z. B. `EP01`). |
| **Anforderung** | Item verlangt Packs (`requiredPacks`); fehlen sie, ist das Item im Spiel ggf. unvollständig. |

---

## 5. Use Cases (funktionale Anforderungen)

### 5.1 Galerie

| ID | Use Case | Beschreibung | Priorität |
|---|---|---|---|
| UC-01 | **Suchen** | Freitextsuche über die neue Galerie-API, optional Filter (Kategorie Haushalt/Lot/Raum, Pack, Sortierung, Hashtag, Ersteller). Ergebnisse als Karten mit Vorschaubild, Name, Ersteller, Typ, Größe. | MUSS |
| UC-02 | **Detailansicht** | Großes Vorschaubild(er), Name, Beschreibung, Ersteller, Lot-Größe, benötigte Packs (mit Symbol, ob installiert), Typ, Downloadzahl. | MUSS |
| UC-03 | **Ein-Klick-Installation** | „Herunterladen“ im Detail oder direkt auf der Karte: Download + Tray-Installation ohne weitere Schritte. Fortschritt und Erfolgsmeldung („Fertig! In deiner Bibliothek.“). | MUSS |
| UC-04 | **Link einfügen** | Galerie-URL (Item, Profil, Hashtag) per Einfügen oder Drag-&-Drop → Item erkennen und anbieten. | MUSS |
| UC-05 | **Galerie durchstöbern** | Startseite mit Kategorien (Neueste, Beliebteste, Trends) ohne Sucheingabe. | SOLL |
| UC-06 | **Batch / Hashtag-Sammlung** | Mehrere Items markieren oder Hashtag-/Ersteller-Seite komplett herunterladen, mit Warteschlange und Abbruch. | SOLL |
| UC-07 | **Duplikat-Erkennung** | Bereits installierte Items werden als „installiert“ markiert und nicht doppelt geschrieben. | MUSS |
| UC-08 | **Pack-Prüfung** | Vor dem Download Warnung, wenn benötigte Packs fehlen; Liste der fehlenden Packs mit Namen. | SOLL |

### 5.2 Tray-/Inhaltsverwaltung

| ID | Use Case | Beschreibung | Priorität |
|---|---|---|---|
| UC-09 | **Installierte Inhalte anzeigen** | **Eine** Liste aller Inhalte im Tray – verwaltete und fremde (nicht vom Programm installierte) – mit Vorschaubild, Name, Typ, Ersteller, Installationsdatum, Dateigröße, zugehörige Dateien; fremde Inhalte sind sichtbar gekennzeichnet (z. B. „nicht von uns installiert“). | MUSS |
| UC-10 | **Löschen (Deinstallieren)** | Einzelne oder mehrere Inhalte entfernen – mit Bestätigung („Wirklich löschen?“); Standard: **Papierkorb** (wiederherstellbar), optional endgültig (Einstellung). Gilt auch für fremde Tray-Dateien. | MUSS |
| UC-11 | **Aufräumen / Duplikate** | Doppelte Items (gleicher `remoteId`/Name) finden, verwaiste Dateien (Payload ohne `.trayitem` oder umgekehrt) anzeigen und bereinigen. | SOLL |
| UC-12 | **Backup & Restore** | Kompletten Tray-Ordner oder ausgewählte Items als ZIP exportieren und wieder importieren. | SOLL |
| UC-13 | **Tray-Ordner öffnen** | Schaltfläche öffnet den Tray-Ordner im Explorer (für Oma: „Ordner anzeigen“). | SOLL |
| UC-14 | **Spielstatus prüfen** | Warnung, wenn Sims 4 läuft (Tray-Dateien sind dann ggf. gesperrt) → „Bitte Spiel schließen“. | MUSS |
| UC-15 | **Installationsprotokoll** | Historie: was wann installiert/gelöscht, mit Quelle (Galerie-Link), Export als Text/JSON. | KANN |
| UC-24 | **Vorschaubilder** | Vorschaubilder/Thumbnails für alle Karten, Detailansichten und Einträge in „Meine Sachen“ laden und anzeigen (inkl. Cache, Platzhalter, Lazy-Loading). | MUSS |
| UC-25 | **ZIP-/Ordner-Import** | Tray-Dateien per ZIP oder Ordner (Drag & Drop / Auswahl) importieren: validieren, in den Tray-Ordner übernehmen, in „Meine Sachen“ verwalten. | MUSS |
| UC-26 | **Mod-Manager** | Lokalen Mods-Ordner scannen (`.package`, `.ts4script`), DBPF-/ZIP-Header prüfen, Duplikate/Namenskonflikte/Warnungen anzeigen, Aktivieren/Deaktivieren per Umbenennen, Löschen mit Papierkorb; keine Mod-Downloads. | SOLL |
| UC-27 | **Fehlerprotokolle** | Lokale `lastException*`-/`lastUIException*`-/`lastCrash*`-Protokolle lesen, Fehlerzeilen/Referenzen extrahieren und mit Mods sowie Installationen korrelieren. | SOLL |

### 5.3 Store (Phase 2/3, experimentell)

| ID | Use Case | Beschreibung | Priorität |
|---|---|---|---|
| UC-16 | **Store-Katalog** | Liste aller Packs des Stores mit Vorschaubild, Name, Typ, Preis, Pack-Code und Status („installiert“ / „kaufbar“). | SOLL |
| UC-17 | **Kauf-Link** | „Kaufen“ öffnet die Store-Seite im Browser. | SOLL |
| UC-18 | **Pack-Status** | Erkennen, welche Packs im Spielverzeichnis installiert sind (`Delta/EP01`, `EP01`, `Game/Bin/Packs/GP01`, …), Abgleich mit Katalog. | SOLL |
| UC-19 | **Packs kostenlos übernehmen** | Packs aus einer vorhandenen kostenlosen EA-Basisinstallation (`<Quelle>/Delta/<CODE>`) in den Ziel-Spielordner kopieren (Backup, kein Manifest nötig) oder experimentell per Manifest (`data/packs/<CODE>.json`/`--manifest`) installieren. Kein automatischer CDN-/Entitlement-Abgleich. Details §6.3. | KANN (RE) |
| UC-20 | **Kostenlose Store-Inhalte** | Kostenlose Store-Objekte/Kits: derzeit nur Katalog/Store-Link, noch kein Einzelobjekt-Download. | KANN |

### 5.4 Einstellungen (minimal)

| ID | Use Case | Beschreibung | Priorität |
|---|---|---|---|
| UC-21 | **Tray-Pfad** | Automatisch erkennen (inkl. OneDrive-Dokumente, deutsches Windows); nur bei Bedarf manuell wählbar. | MUSS |
| UC-22 | **Spielverzeichnis** | Automatisch suchen (Registry, Standardpfade), manuell wählbar (für Pack-Status). | SOLL |
| UC-23 | **Sprache** | Deutsch (Standard), Englisch. | SOLL |

---

## 6. Funktionskonzept im Detail

### 6.1 Datenfluss Galerie-Download

```
[Suche/URL] ──► Gallery-Connector ──► Item-Metadaten (slug, type)
                    │
                    ▼
            TrayMetadata (alte API; bei Fehler Drop-Detail + legacy_from_detail)
                    │
        ┌───────────┼────────────────┐
        ▼           ▼                ▼
  Payload (.dat)  Thumbnails     Pack-Prüfung
        │           │
        ▼           ▼
   Tray-Builder (Protobuf, Header, Konvertierung, ID-Remapping)
        │
        ▼
   Tray-Paket (Dateiliste im Temp-Ordner)
        │
        ▼
   Tray-Installer (Spiel geschlossen? Pfad? Duplikat? Backup?) ──► Tray-Ordner
        │
        ▼
   Manifest/Verwaltungsdatenbank (SQLite/JSON) ──► Inhaltsverwaltung (UC-09..15)
```

**Quellen (verifiziert am 2026-12-16):**

- Suche: `GET https://drop-api.ea.com/ugx/the-sims-4/list-items?locale=en&search=<q>`
  → `data.items[]` mit `slug`, `name`, `type`, `thumbnailUrl`, `downloadsCount`, `favouritesCount`, `creatorName`.
- Filter: `GET https://drop-api.ea.com/ugx/the-sims-4/filters?locale=de` → Kategorien, Sortierungen, 100 Packs (`packCode`, `displayName`, `packType`).
- Detail: `GET https://drop-api.ea.com/ugx/the-sims-4/item/{urlenc(slug)}` (inkl. `requiredPacks`, `images`, `typeDetails`).
- Tray-Metadaten: `GET https://thesims-api.ea.com/api/gallery/v1/sims/{urlenc(slug)}` (Protobuf-JSON). **Fallback seit 0.2.2:** schlägt die alte API fehl (live am 20.12.2026: HTTP 503), wird `GET https://drop-api.ea.com/ugx/the-sims-4/item/{urlenc(slug)}` abgerufen und `legacy_from_detail` baut daraus die Tray-Metadaten (Typ, Name, Beschreibung, Creator, Zähler, `typeDetails`).
- Payload: `GET http://sims4cdn.ea.com/content-prod.ts4/prod/{folder}/{GUID}.dat`
  - `GUID` = Base64-Slug dekodiert, als Hex-UUID (Großbuchstaben, mit Bindestrichen).
  - `folder` = 32-Bit-Hash über die GUID-Zeichenkette (FNV-ähnlich: `h=2166136261; h += (h<<1)+(h<<4)+(h<<7)+(h<<8)+(h<<24); h ^= c`; `folder = '0x' + hex(h % 10000)`, 8-stellig).
  - Muss in exakter 32-Bit-JS-Semantik nachgebaut werden (Referenz: `download.mjs`, `getFolder()`).
- Vorschaubilder: `https://athena.thesims.com/v2/images/{type-1}/{folder}/{GUID}/{NN}.jpg`.
- Bekannte Grenzen: Die neue Galerie liefert **keinen** Download-Link; die Tray-Dateien werden clientseitig aus Metadaten + Payload rekonstruiert (Reverse-Engineering-Stand). Die alte Galerie-API (`thesims-api.ea.com`) kann jederzeit wegbrechen; seit 0.2.2 trägt der Drop-Detail-Fallback Downloads, solange die Drop-API liefert. Scheitern beide Quellen, bricht der Download mit beiden Ursachen im Fehler ab. Weitere Fallbacks (z. B. Item-Bilder) sind offen (§10.3).

**Unterstützte Item-Typen:** Lots (`EXCHANGE_BLUEPRINT`), Haushalte (`EXCHANGE_HOUSEHOLD`), Räume (`EXCHANGE_ROOM`). Alle drei Typen müssen gebaut, getestet und in der UI gleich behandelt werden (Räume: `.room` + `.rmi`).

### 6.2 Tray-Dateiformat (Spezifikation)

| Datei | Inhalt |
|---|---|
| `0x00000002!0x{id16}.trayitem` | 8-Byte-Prefix (4×`0x00` + `uint32LE` Länge) + `EA.Sims4.Network.TrayMetadata` (Protobuf). `id` = Zufalls-`uint64` je Installation. |
| `0x00000000!0x{id16}.blueprint` / `.room` / `.householdbinary` | 4 Byte Version (`1`) + `uint32LE` Länge + Payload. |
| Haushalt | Zusätzlich Haushalts-Payload mit remappten Sim-/Familien-IDs (`sim_id`, `significant_other`, `genealogy.family_relations`) und `hhi`/`sgi`-Dateien. |
| `0x{gruppe}!0x{id16}.bpi` / `.rmi` | Vorschaubilder: Gruppe `2` = 300×200; Gruppe `3` = 591×394; weitere Bilder `3 + (1<<(4*type))*(i-1)`. |

Quelle der Regeln: `download.mjs` (aus dem Userscript von nrksu1tan/Anadius). Der Tray-Builder
muss die Dateinamen, Header und Protobuf-Serialisierung **bitgleich** erzeugen (Fixture-Tests, §12).
Bei fehlender alter API liefert `legacy_from_detail` ein minimales TrayMetadata aus der Drop-Detail-API;
Haushaltsmitglieder und Raum-/Grundstücksdaten stammen aus `typeDetails` (derzeit mit synthetischen
JSON-Fixtures getestet, §12.1).

### 6.3 Store & kostenpflichtige Packs

**Phase 2 – Store-Katalog (umgesetzt):**
- Store-Liste wird aus den Build-Daten der Next.js-Store-Seite gelesen (50 Produkte); Pack-Code primär aus Shop-Slug, danach Alias-/Titelabgleich. Anzeige mit Preis, Status und Kauf-Link; kein Login nötig.
- Pack-Status scannt das aktuelle EA-App-Layout `<Spielordner>/Delta/<CODE>` (nicht leer), die alte Ablage `<Spielordner>/<CODE>` sowie `Game/Bin/Packs/<CODE>` (EP/GP/SP/FP + mindestens eine Ziffer, case-insensitive, Unicode-sicher).

**Phase 3 – Packs kostenlos übernehmen (umgesetzt, ohne Manifest):**
- **Kernbefund (21.12.2026):** Die kostenlose EA-Basisinstallation von Die Sims 4 (`claim`/Download über die EA App, 26,37 GB) enthält im Basis-Archiv bereits die Delta-Dateien **aller** Packs. Die EA App legt sie unter `<Spiel>/Delta/<CODE>` ab (z. B. `Delta/EP01`, 119 Pack-Ordner: EP01–EP21, GP01–GP12, SP01–SP87, FP01; Delta zusammen ca. 6,67 GB). Packs müssen also nicht einzeln gekauft/geclaimt werden; die Pack-Deltas sind Teil des kostenlosen Basis-Downloads. Ein Manifest ist dafür nicht nötig.
- **Umsetzung:** `crates/core/src/game.rs` erkennt/verwendet das aktuelle Layout `Delta/<CODE>` (plus alte Layouts `<CODE>` und `Game/Bin/Packs/<CODE>`). `crates/store/src/lib.rs` bietet `import_pack_from_install(source_game_dir, data_dir, game_dir, code)` und `import_all_packs_from_install(...)`: kopiert `<Quelle>/Delta/<CODE>` nach `<Ziel>/Delta/<CODE>`, sichert einen vorhandenen Zielordner vorher als ZIP unter `data/backups/` und meldet Dateien/Bytes/Ziel. Kein Netzwerk, kein Manifest, kein EA-Login im Tool nötig.
- **UI/CLI:** Store-Tab-Button „📦 Packs aus EA-App übernehmen“ nutzt automatisch die Standard-EA-Basisinstallation (`%ProgramFiles%\EA Games\The Sims 4`, `%ProgramFiles(x86)%\EA Games\The Sims 4` bzw. Origin-Pfad) und den eingestellten Spielordner. CLI: `sims4cm packs-import --source "C:\Program Files\EA Games\The Sims 4" --game "D:\Spiel"` (ohne Codes = alle; optional Codes wie `EP01 GP05`). Der bisherige Manifest-Weg bleibt als optionaler Fallback verfügbar (`data/packs/<CODE>.json`, `--manifest`, Remote-Template; im Repo keine Manifeste).
- **Manifestformat (optional):** `{"code":"EP01","name":"...","version":"...","files":[{"url":"https://...","path":"...","sha256":"optional","size":optional}]}`. Erlaubte URL-Schemata: `http`, `https`, `file`; `path` wird gegen Path-Traversal geprüft, `sha256`/`size` werden geprüft, sofern angegeben. Installation mit Backup; Ziel ist `pack_dir` (aktuell `<Spiel>/Delta/<CODE>`, bei alter Installation `<Spiel>/<CODE>`).
- **Voraussetzung für den kostenlosen Import:** Auf dem PC existiert die kostenlose EA-Basisinstallation (oder ein entpacktes Basis-Archiv) mit `Delta/<CODE>`. Die EA App beansprucht die Basisversion kostenlos; das Pack-Archiv-Format ist ZIP64 mit Range-Unterstützung (CA. 27,27 GB; signierte `downloadUrl` nur mit EA-Token, ohne Token HTTP 403). Ein vollständiger Base-Download im Tool selbst (Token/Claim) ist nicht implementiert; der Import aus der EA-Installation ist der stabile, login-freie Weg.
- **Nicht implementiert/offen:** automatischer Download des Basis-Archivs im Tool (EA-Token/Claim nötig), Entitlement-Umgehung, Resume für den Manifest-Download, belastbare rechtliche/ToS-Bewertung. Die in §14 genannten Risiken bleiben.
- **Fallback:** Katalog + Kauf-Link + Pack-Status + EA-Import funktionieren unabhängig vom Manifest; schlägt eine Manifest-Installation im Abhängigkeitsdialog fehl, wird der Galerie-Inhalt trotzdem heruntergeladen.

### 6.4 Tray-/Inhaltsverwaltung

- **Verwaltungsdatenbank:** lokale SQLite (oder JSON) im Programmordner `data/`. Pro Installation: `install_id`, `source_type` (gallery/store), `slug`, `remote_id`, `name`, `creator`, `item_type`, `installed_at`, `files[]`, `required_packs[]`, `source_url`, `payload_sha256`, `thumbnail_path`, `status`.
- **Erkennung fremder Dateien:** Tray-Dateien, die nicht in der DB stehen, werden als „nicht verwaltet“ gelistet (Name aus `.trayitem`-Metadaten lesbar), damit der Nutzer nichts verliert; Löschen nur nach Bestätigung.
- **Löschen:** Dateien in den Papierkorb (Windows-API) + DB-Eintrag entfernen; „Wiederherstellen“ aus Papierkorb nur über Explorer möglich (Hinweis).
- **Import:** Es gibt keine offizielle Doku, welche Tray-Dateien zusammengehören → Erkennung über gemeinsame `id` im Dateinamen (`0x…!0x{id}.ext`). Gleiche ID = ein Item. Das ist das Zuordnungskriterium für Installieren/Anzeigen/Löschen.
- **Duplikate:** gleicher `remote_id` (GUID) oder gleicher Name+Ersteller.
- **Backup:** ZIP-Export mit Manifest; Restore überschreibt/ergänzt.

### 6.5 Spielversion anzeigen (ohne Kompatibilitätsprüfung)

Ein Kompatibilitäts-Warnsystem (Mindestversionen pro Pack, Datums-Heuristik) wurde verworfen: Die Galerie-API liefert keine belastbare Mindest-Spielversion, die Ableitung aus einer gepflegten Pack-Tabelle wäre lückenhaft und würde eher verunsichern. Stattdessen zeigt das Programm die **installierte Spielversion** und die **erkannten Packs** klar an (Statusleiste + Einstellungen).

**Ermittlung der installierten Spielversion (erste erfolgreiche Quelle gewinnt):**
1. Manuelle Angabe in den Einstellungen (überschreibt alles; Notnagel, z. B. wenn nichts gefunden wird).
2. `…/Electronic Arts/The Sims 4/GameVersion.txt` im Dokumente-Ordner (wird vom Spiel geschrieben; auch bei lokalen Installationen vorhanden).
3. PE-Dateiversion (`VS_FIXEDFILEINFO`) von `Game/Bin/TS4_x64.exe` bzw. `TS4.exe` im Spielverzeichnis.
4. Sonst „Version unbekannt“ – kein Blocker, nur Anzeige mit Hinweis auf manuelle Eingabe.

**Ermittlung des Spielverzeichnisses:** manuelle Einstellung, `SIMS4_GAME_DIR`, Registry (`HKLM\\SOFTWARE\\WOW6432Node\\Maxis\\The Sims 4`, `…\\EA Games\\The Sims 4`, `HKCU\\Software\\Maxis\\The Sims 4`), Steam-Bibliotheken (`appmanifest_1222670.acf`), übliche Standardpfade. Validierung: `Game/Bin/TS4_x64.exe` oder `Game/Bin/Packs` vorhanden.

**Installierte Packs:** Pack-Ordner direkt `<Spielordner>/<CODE>` (nicht leer) sowie alte Ablage `<Spielordner>/Game/Bin/Packs/<CODE>`; erkannt werden `EP/GP/SP/FP` + mindestens eine Ziffer, case-insensitive und Unicode-sicher. Anzeige als Liste/Anzahl, ohne Warnungen; leere Ordner zählen nicht.

---

## 7. Systemarchitektur

### 7.1 Schichten

```
┌────────────────────────────────────────────────────────────┐
│ UI (Windows, deutsch, Oma-tauglich)                        │
│  Galerie · Meine Sachen · Mods · Fehler · Store · Einstellungen │
└───────────────────────┬────────────────────────────────────┘
                        │ (MVVM / Commands)
┌───────────────────────▼────────────────────────────────────┐
│ Application Core (Orchestrierung, Queue, Settings, Logging)│
│  DownloadJob · InstallService · LibraryService · StoreSvc  │
└───┬───────────────┬───────────────┬───────────────┬────────┘
    │               │               │               │
┌───▼────┐  ┌───────▼──────┐  ┌─────▼──────┐  ┌─────▼────────┐
│Gallery │  │ Tray Builder │  │ Tray       │  │ Store / Pack │
│Connector│ │ + Protobuf   │  │ Installer  │  │ Connector    │
│+Resolver│ │ + Image      │  │ + Library  │  │ + Manifest   │
│        │  │   Processing │  │   DB       │  │              │
└───┬────┘  └───────┬──────┘  └─────┬──────┘  └─────┬────────┘
    │               │               │               │
   HTTP          Protobuf       Dateisystem      HTTP/FS
```

### 7.2 Technologieauswahl

**Entscheidung: Rust** (User-Vorgabe, m00325). Begründung: kleinste portable EXE, keine Runtime,
keine WebView-Abhängigkeit, speichersicher, sehr gute Test-/Fehlerkultur (typisierte Fehler,
`thiserror`/`miette`, Contract-Tests). Der JS-Prototyp bleibt als **Referenz und Test-Orakel**
(`download.mjs` + Fixtures) im Repo.

| Option | Größe (Release) | Abhängigkeiten | Bewertung |
|---|---|---|---|
| **Rust + Slint (Software-Renderer)** | **~13 MB EXE, ZIP ~8,8 MB ≤ 15 MB** | keine (kein WebView2, keine GPU nötig → läuft auch in der Test-VM ohne Grafiktreiber) | **Empfohlen** |
| Rust + egui/eframe (wgpu/glow) | ~8–15 MB | GPU-Treiber bzw. DX12/WARP; auf nackter VM riskanter | Alternative, wenn Slint-UI zu unflexibel |
| Tauri 2 (Rust-Core + Web-UI) | ~10–20 MB | **WebView2-Runtime** nötig (Win10 nicht garantiert) → nicht „alles dabei“ | verworfen |
| C#/.NET 8 WPF self-contained | 70–100 MB | keine Runtime, aber groß | verworfen (Platz) |
| Electron portable | 150–250 MB | Node/Chromium eingebettet | verworfen (Platz) |

**UI-Framework (entschieden):** Slint (deklarative `.slint`-Dateien, Software-Renderer,
große Schriften, Bilder, Fortschrittsbalken). Auf der VM ohne GPU-Treiber verifiziert;
„Meine Sachen“/Galerie nutzen kompakte, zweizeilige Toolbars gegen abgeschnittene Labels.

**Crates (Größenbudget beachten):**
- HTTP: `ureq` + `rustls` (kein OpenSSL, kein Tokio; Wurzelzertifikate eingebettet)
- Protobuf: eigener schlanker Codec (`crates/gallery/src/protobuf.rs`) + Schema-Walker aus `bundle.min.json`; kein `prost`/`protoc` nötig (kleinere Binary, keine Build-Abhängigkeit).
- Bilder: `image` (JPEG dekodieren/skalieren/zuschneiden; ggf. `zune-jpeg`/`jpeg-encoder` für kleinere Binary)
- ZIP: `zip`; DB: `rusqlite` (bundled) mit Migrationen; Einstellungen als JSON
- Fehler: `thiserror` (Bibliothek) + eigenes Diagnose-Modell; CLI: `clap`
- Keine Async-Runtime; `ureq` läuft synchron in Worker-Threads
- **DB: `rusqlite` (bundled)** – beschlossen (m00360); Schema-Migrationen von Anfang an.
- **UI-Entscheidung (2026-12-17): Slint** – P0-Spike auf der VM: Software-Renderer startet
  ohne GPU-Treiber, 24 Karten mit Bildern flüssig, Release-UI-EXE 12,1 MB (ZIP mit CLI 8,4 MB).
  egui (glow/wgpu) wurde nicht gewählt; Details in §15.3.

**Paketierung:**
- `Sims4ContentManager.exe` (UI; `windows_subsystem = "windows"`, statisch gelinkt) und `sims4cm.exe` (CLI).
- Daneben `data/` (Einstellungen, Verwaltungs-DB, Logs, Cache) sowie optional `data/packs/` – wird beim ersten Start angelegt.
- Kein Installer, keine Admin-Rechte, keine Registry-Schreibzugriffe (nur lesen), keine Runtime.
- Release als `Sims4ContentManager-X.Y.Z-windows.zip` mit beiden EXEs, `README.md`, `LICENSE` (Ziel ≤ 15 MB), lauffähig von USB-Stick.
- Stand 0.2.3: UI-EXE 12.830.208 B, CLI-EXE 4.141.056 B, Release-ZIP 8.826.813 B.

**Größenbudget (NFR):** EXE ≤ 13 MB (Ziel 12 MiB; Stand 0.2.3: 12,83 MB dezimal), Release-ZIP ≤ 15 MB, RAM im Leerlauf ≤ 120 MB,
dauerhafte Daten (DB+Logs) ≤ 5 MB ohne Cache, Cache optional löschbar.

### 7.3 Module (Verantwortlichkeiten)

| Modul | Aufgabe |
|---|---|
| `Gallery.Connector` | Suche, Filter, Detail (Drop-API), URL-Parsing (Item/Profil/Hashtag), HTTP-Client mit Retry/Backoff, Caching. |
| `Gallery.Resolver` | Slug → GUID → Payload-URL/Thumbnails; Tray-Metadaten (Legacy-API) mit Drop-Detail-Fallback (`legacy_from_detail`); Typ-Erkennung. |
| `Tray.Protobuf` | Schema (`TrayMetadata`, `FamilyData`, …) aus `bundle.min.json`; eigener Parse/Serialize-Codec mit Defaults/Enums/Long-Semantik wie im JS-Prototyp (kein `prost`). |
| `Tray.Builder` | Erzeugt Tray-Dateien (Header, Dateinamen, ID-Remapping, Thumbnails schneiden/skalieren). |
| `Tray.Installer` | Tray-Pfad-Erkennung (inkl. OneDrive/Deutsch), Spiel-Prozessprüfung, Dateien schreiben (atomar), Papierkorb-Löschen, Backup/Restore. |
| `Library.Manager` | Verwaltungs-DB (SQLite), „Meine Sachen“, Duplikate, verwaiste Dateien, Historie, Mod-/Fehler-Zeitverlauf. |
| `Store.Connector` | Store-Katalog, Bilder, Preise, Kauf-Links; Pack-Erkennung im Spielverzeichnis (`Delta/<CODE>`, `<CODE>` + `Game/Bin/Packs`). |
| `Pack.Unlocker` | Phase 3: Import aus der kostenlosen EA-Basisinstallation (`Delta/<CODE>`) ohne Manifest; optional Manifeste aus `--manifest`/`data/packs`/Remote-URL, Download, Integritätsprüfung, Backup. |
| `Diagnostics` | Mod-Manager (Scannen, Header-Prüfung, Duplikate, Aktivieren/Deaktivieren, Papierkorb), Fehlerprotokoll-Auswertung und Korrelation. |
| `Core` | Settings, Logging (rotierend, deutsch), Pfade, Spiel-/Pack-Erkennung, PE-Version, Fehlertypen. |
| `UI` | Fenster mit sechs Reitern (Galerie, Meine Sachen, Mods, Fehler, Store, Einstellungen), Karten, Detail, Queue-/Fehlerdialoge. |

---

## 8. Benutzeroberfläche (Oma-tauglich)

**Grundregeln:** ein Fenster, große Schrift (≥ 16 pt, skaliert), große Schaltflächen (≥ 48 px),
maximal 2 Ebenen Navigation, keine Fachbegriffe („Installieren“, „Löschen“, „Meine Sachen“),
deutsche Klartexte, Farben mit starkem Kontrast, Tastaturbedienung optional, alles per Maus
erreichbar, jede Aktion mit sichtbarer Rückmeldung.

**Fensteraufbau:**
```
┌─────────────────────────────────────────────────────────────┐
│  Sims 4 Sachen   [Galerie] [Meine Sachen] [Mods] [Fehler]  │
│                              [Store] [Einstellungen]        │
├─────────────────────────────────────────────────────────────┤
│  ┌───────────────────────────────────────────┐  [ Suchen ]  │
│  │  Was möchtest du finden?   (große Lupe)   │              │
│  └───────────────────────────────────────────┘  Filter ▾    │
│                                                             │
│  Kategorien:  (Alles) (Häuser) (Haushalte) (Zimmer)        │
│  Sortierung:  Neueste · Beliebteste · Trends               │
│                                                             │
│  ┌───────────┐ ┌───────────┐ ┌───────────┐                  │
│  │ Bild      │ │ Bild      │ │ Bild      │                  │
│  │ Name      │ │ Name      │ │ Name      │                  │
│  │ von X     │ │ von X     │ │ von X     │                  │
│  │ [Laden]   │ │ [Öffnen]  │ │ [Laden]   │                  │
│  └───────────┘ └───────────┘ └───────────┘                  │
└─────────────────────────────────────────────────────────────┘
```

**Ablauf für Oma (Happy Path):**
1. EXE doppelklicken → Fenster öffnet, die Galerie lädt sofort aktuelle Inhalte ohne Klick, Tray-Ordner automatisch erkannt, kleine Statuszeile: „Alles bereit. Dein Sims-4-Ordner wurde gefunden.“
2. Suchbegriff tippen (z. B. „Weihnachten“) → Karten erscheinen.
3. Auf „Herunterladen“ drücken → großer Fortschrittsbalken + Texte („Bild wird geladen …“, „Wird installiert …“).
4. Fertigmeldung mit großem grünen Haken: **„Fertig! Starte Sims 4 und schau in deine Bibliothek.“** Button „Sims 4 starten“ (falls Spielpfad bekannt) und „Weiter stöbern“.
5. Bei Fehlern: verständlicher Satz + „Nochmal versuchen“-Button („Das Internet hat gerade nicht geantwortet. Nochmal versuchen?“).

**Tab „Meine Sachen“ (Inhaltsverwaltung):**
- Liste/Kacheln aller installierten Inhalte (verwaltet + fremd), Suche, Filter nach Typ.
- Je Eintrag: Bild, Name, Ersteller, Typ, Größe, Datum, Status „Installiert“.
- Aktionen: **Löschen** (mit Bestätigung „Wirklich löschen? Der Inhalt verschwindet aus deiner Bibliothek.“), „Ordner zeigen“, „Als ZIP sichern“.
- Kopfzeile: „Alle als ZIP sichern“, „Doppelte finden“, „Kaputte/verwaiste Dateien prüfen“.
- Gesperrte Dateien (Spiel läuft) → Hinweis „Bitte schließe zuerst Sims 4.“

**Tab „Store“ (Phase 2/3):**
- Pack-Kacheln mit Bild, Name, Typ, Preis, Status „Installiert“ / „Nicht installiert“.
- Buttons: „Im Browser“ (Kauf-Link), „Laden (experimentell)“ (Manifest, falls vorhanden) und „📦 Packs aus EA-App übernehmen“ (kopiert alle Packs aus der kostenlosen EA-Basisinstallation `Delta/<CODE>` mit Backup; kein Manifest nötig).
- Klarer Hinweis: „Packs aus der kostenlosen EA-Basisinstallation (Delta/<CODE>) übernehmen – ohne Manifest; experimentelle Manifest-Downloads können bei Updates nicht mehr funktionieren.“

**Tab „Mods“:** lokale Mods scannen und verwalten (Aktiv/Deaktiviert, Duplikate, Namenskonflikte, Header-Warnungen, Papierkorb); keine Downloads.

**Tab „Fehler“:** lokale Spiel-Fehlerprotokolle lesen, Fehlerereignisse und verdächtige/fehlende Mods anzeigen, Korrelationen zu kürzlichen Änderungen; rein lokal.

**Erster Start:** keine Wizard-Seite; nur automatische Pfaderkennung. Wenn kein Tray-Ordner
gefunden wird: eine große Frage mit „Ordner suchen“-Knopf und verständlicher Erklärung.

---

## 9. Datenmodell (Auszug)

```
GalleryItem
  slug (b64), guid, remoteId, name, description, creatorName, creatorId,
  itemType (lot|household|room), sizeX, sizeZ, lotType, bedrooms, baths,
  thumbnailUrl, imageUrls[], downloadsCount, favouritesCount,
  requiredPacks[{packCode, displayName, packType, installed?}],
  sourceUrl, fetchedAt

TrayArtifact
  id (uint64, neu je Installation), group, extension, fileName, bytes, sha256

InstalledItem
  installId, remoteId, slug, name, creatorName, itemType,
  installedAt, trayPath, files[TrayArtifact], requiredPacks[],
  sourceType (gallery|store|manual), sourceUrl, origin (app|foreign),
  packCodesUsed[], notes

Pack
  packCode, displayName, packType, storeUrl, imageUrl, price,
  installedInGame (bool), installedByApp (bool), files[], manifestUrl?

Settings (crates/core/src/settings.rs, JSON)
  tray_dir, game_dir, mods_dir, game_version_manual, locale,
  delete_to_trash, last_update_check, skipped_update_version

DownloadJob
  jobId, item, state (queued|resolving|downloading|building|installing|done|failed|cancelled),
  progress, startedAt, finishedAt, error{code, message, retryable}
```

Persistenz (beschlossen m00360): **SQLite** (`data/library.db`, `rusqlite` bundled) mit
Schema-Version + Migrationen; Einstellungen in `data/settings.json`; Logs in `data/logs/`
(max. 5 Dateien à 5 MB). Tabellen: `installed_items`, `item_files`, `packs`, `pack_files`,
`history`, `thumbnails_cache`, `meta` (Schema-Version) sowie seit Schema v2 `mod_seen` und
`error_events` für Zeitverlauf/Korrelation.

---

## 10. Fehlerbehandlung, Diagnose & API-Drift-Erkennung

### 10.1 Fehlermodell (sehr aussagekräftige Meldungen)

Jeder Fehler ist ein typisierter Datensatz `AppError` mit stabilen Codes:

```
AppError {
  code:        "E-GAL-004"            // stabil, dokumentiert, testbar
  title:       "Die Galerie antwortet anders als erwartet"   // Oma-Text, deutsch
  user_action: "Bitte aktualisiere das Programm oder versuche es später nochmal."
  detail:      "Feld 'data.items[0].slug' fehlt (Pfad: $.data.items[0]); HTTP 200; Content-Type application/json; Body-Snippet: {...}"
  context:     { endpoint, http_status, content_type, elapsed_ms, url*, response_snippet, schema_path }
  retryable:   bool
  report_id:   "20261216-211500-a3f9"   // Korrelation mit Logdatei
  hint:        "Endpoint-Konfiguration data/endpoints.json prüfen"
}
```

Regeln:
- UI zeigt **title + user_action** groß und verständlich, „Mehr Details“ öffnet `detail/context` mit
  „Bericht kopieren“-Knopf (Text für Bugreport).
- Jede Meldung nennt: **was** passiert ist, **wo** (Host/Endpoint/Pfad), **was erwartet wurde**,
  **was stattdessen kam** (Status, Content-Type, erstes Body-Snippet, JSON-Pfad des abweichenden Feldes).
- Fehlercode-Präfixe: `E-NET` (Netz), `E-GAL` (Galerie-API), `E-TRAY` (Build/Format),
  `E-FS` (Dateisystem/Pfad/Spiel läuft), `E-STORE`, `E-PACK`, `E-INT` (interne Fehler).
- Kein Fehler ohne Kontext: jede Netzwerk-/Parse-Fehlstelle reicht Endpoint + Status + Pfad weiter
  (`map_err` mit `.with_context()`), nie nackte Strings.
- Logdatei `data/logs/app-YYYYMMDD.log` enthält dieselbe `report_id` + vollständigen Kontext.

### 10.2 API-Drift-Erkennung (Canary/Contract-Tests)

Ziel: **sofort merken, wenn EA etwas ändert** – nicht erst, wenn Oma vor einem leeren Fenster sitzt.

**Ist-Stand (20.12.2026):** Der Canary ist als manueller Live-Lauf in CLI und UI verfügbar; Schema-Fingerprint-Snapshots, CI-Workflow und Laufzeit-Selbstprüfung sind noch offen.

1. **Live-Canary** (`sims4cm.exe --selftest --json doctor` bzw. UI `Sims4ContentManager.exe --selftest --json`; `--selftest`/`--json` sind globale Flags):
   - Suche: Antwort enthält `data.items[]`; jedes Item hat `slug`, `type`, `name`, `thumbnailUrl`; Suchtreffer für bekannte Slugs (z. B. Christmas Train) müssen gefunden werden.
   - Filter: Kategorien `household|lot|room`, Sortierungen, `packs[]` mit `packCode`.
   - Detail: `requiredPacks`, `images`, `typeDetails` vorhanden.
   - Tray-Metadaten: zuerst Legacy-API (`remoteId`, `type`, `name`, Metadaten, Thumbnail-Anzahl, bekannter Enum-Wert); bei Fehler **Fallback** auf Drop-Detail + `legacy_from_detail` und `prepare_tray`. Legacy-Fehler + erfolgreicher Fallback = `ok` mit Hinweis; scheitern beide Quellen oder die Encodierung = breaking Drift.
   - Payload-CDN: GET liefert 200, 8-Byte-Header valide, Länge == Header-Länge, Payload nicht leer.
   - Thumbnail-CDN: 200, JPEG, Dimensionen 300×200 bzw. 591×394.
   - **Schema-Fingerprint:** erwartete Feldmengen je Endpoint (Snapshot in `tests/contracts/*.json`). **Noch offen** – der Canary prüft derzeit Pflichtfelder, aber keine vollständigen Snapshots/Diffs; `tests/contracts/` ist leer.
2. **Laufzeit-Selbstprüfung:** geplant (vor dem ersten Download je Sitzung bzw. 1×/Tag); derzeit nur manueller Canary. Bei Drift: klare Meldung mit Code + „Bericht kopieren“, Betrieb im Offline-/Cache-Modus statt Absturz.
3. **Externer Wächter:** CI-Workflow (täglich) **noch nicht angelegt** (`.github/` fehlt); manueller Lauf liefert maschinenlesbaren JSON-Bericht.
4. **Endpunkt-Konfiguration:** Hosts/Pfade/Query-Parameter in `data/endpoints.json` (mit eingebauten Defaults, Overrides möglich) → Notfall-Fix ohne neues Binary.
5. **Fixtures statt Live-Zwang:** `tests/fixtures/` ist derzeit leer; die vorhandenen Offline-Tests nutzen synthetische JSON-/Protobuf-Fixtures im Code. Echte aufgezeichnete Antworten (JSON/Protobuf/JPEG/Payload) und Contract-Snapshots sind noch offen.

### 10.3 Randfälle

| Fall | Verhalten |
|---|---|
| Item gelöscht/privat (404) | Meldung „Dieser Inhalt ist nicht mehr in der Galerie.“, Karte ausblenden. |
| Payload-URL nicht auflösbar | Fallback: Metadaten/Detail-API nutzen, Fehler melden; kein halbes Paket installieren. |
| Alte Metadaten-API weg | **Eingetreten (HTTP 503, 20.12.2026):** Drop-Detail-API + `legacy_from_detail` bauen ein minimales TrayMetadata; scheitert auch das, Fehler mit beiden Ursachen und Slug. Weitere Fallbacks (z. B. Item-Bilder) offen. |
| Alte Suche/Filter weg | Suche über `/ugx/.../list-items`; Filter lokal aus `/filters`. |
| Rate-Limit/Netzwerkfehler | Retry mit Backoff (3×), Fortsetzen bei Abbruch, verständliche Meldung. |
| Thumbnail fehlt/kaputt | Platzhalterbild; Download nicht abbrechen, wenn Kern-Payload da ist. |
| Tray-Datei schon vorhanden | Duplikat-Erkennung über `remoteId`; Standard „überspringen“, Option „ersetzen“. |
| Sims 4 läuft | Dateien gesperrt → freundlicher Hinweis, Queue pausiert. |
| OneDrive-Dokumente / abweichender Pfad | Tray-Pfad-Suche über KnownFolders + `OneDrive\Dokumente` + Registry; manuelle Auswahl als Fallback. |
| Kein Tray-Ordner vorhanden | Anlegen anbieten (bzw. Pfad wählen). |
| Spiel nicht installiert (Test-VM) | Galerie-Suche/Download/Verwaltung funktionieren vollständig; Hinweis „Spielordner nicht gefunden – nur Galerie-Modus“. |
| Spiel-Update ändert Formate | Schema-Validierung; betroffene Jobs mit klarer Meldung abbrechen; Update-Check (optional). |
| Pfadlängen > 260 / Sonderzeichen | Kurze Temp-Pfade, Unicode-fähige Dateinamen, kein Verlass auf MAX_PATH. |

### 10.4 Update-Check (beschlossen m00391, erweitert 0.2.2)

- Quelle: öffentliches GitHub-Repo **https://github.com/Nick768/sims4-content-manager**. Statt der API (Ratenlimit) wird die Web-Weiterleitung `GET https://github.com/Nick768/sims4-content-manager/releases/latest` gelesen; der Tag wird aus der finalen Redirect-URL (`/releases/tag/vX.Y.Z`) bzw. einem HTML-Fallback extrahiert. 404 (noch kein Release) gilt als „aktuell“.
- Verhalten: beim Start max. **1×/Tag** still prüfen (Zeitstempel in `data/settings.json`), Timeout kurz (3 s), Fehler still ignorieren (offline blockiert nichts). Bei neuer Version: Hinweis „Neue Version verfügbar (vX.Y.Z)“ mit Changelog („Neu in Version …“), Buttons „Update installieren“ und „Repository öffnen“.
- **Auto-Install (seit 0.2.2):** lädt das passende Release-ZIP (`Sims4ContentManager-X.Y.Z-windows.zip`), entpackt `ui.bin`/`cli.bin` in `%TEMP%\Sims4ContentManager-update-<pid>\files`, erzeugt `update.cmd` bzw. `update.sh`, startet das Skript losgelöst und beendet die App; das Skript wartet auf das Prozessende, ersetzt die tatsächliche `current_exe` (auch umbenannt/Portable-Pfad mit Leerzeichen), aktualisiert optional die CLI-Nachbardatei und startet die neue EXE. Schlägt der Austausch fehl, bleibt die alte Version liegen.
- Zusätzlich Button „Nach Updates suchen“ in den Einstellungen + CLI `sims4cm update` (zeigt Version, Download-URL, Changelog).
- Datenschutz: unauthentifizierter GET auf GitHub; keine Nutzerdaten.
- Veröffentlichung: Releases mit `Sims4ContentManager-X.Y.Z-windows.zip`, Tag `vX.Y.Z`, Release-Notes; Details §10.5.

---

## 11. Nicht-funktionale Anforderungen

| ID | Anforderung |
|---|---|
| NFR-01 | **Portabilität:** läuft von USB-Stick/Ordner ohne Installation, ohne Adminrechte, ohne separate Runtime; alle Abhängigkeiten im Release enthalten. |
| NFR-02 | **Windows:** Windows 10 21H2+ und Windows 11, x64 (arm64 optional). |
| NFR-03 | **Kein Login:** Galerie-Funktionen ohne EA-Konto; keine Zugangsdaten speichern. |
| NFR-04 | **Bedienbarkeit:** Oma-Test: Eine Person ohne Technikkenntnisse schafft Suche→Installation in ≤ 3 Klicks und ≤ 60 s ohne Hilfe. |
| NFR-05 | **Barrierefreiheit:** Schrift skalierbar, Kontrast ≥ 4.5:1, Fokus sichtbar, Tooltips, keine rein farbliche Info, Screenreader-Grundlabels. |
| NFR-06 | **Performance:** Suche < 2 s (netzabhängig), Installation eines Lots < 10 s bei guter Verbindung, UI bleibt reaktionsfähig (async). |
| NFR-07 | **Robustheit:** atomare Installation (erst Temp, dann Move); bei Fehler keine halben Items im Tray; Wiederaufnahme nach Absturz. |
| NFR-08 | **Datenminimierung:** keine Telemetrie, keine Cloud, keine Konten; Netzwerk nur zu EA-/CDN-Hosts und optional Update-Check. |
| NFR-09 | **Nachvollziehbarkeit:** Logdatei mit Zeitstempeln, Fehlercodes, Request-URLs (ohne Tokens). |
| NFR-10 | **Aktualisierbarkeit:** Endpunkt-Konfiguration austauschbar (JSON-Konfig + Overrides), damit API-Änderungen ohne Code-Release möglich sind. |
| NFR-11 | **Größe:** EXE ≤ 13 MB (Ziel 12 MiB; Stand 0.2.3: UI 12,83 MB dezimal, CLI 4,14 MB), Release-ZIP ≤ 15 MB, RAM im Leerlauf ≤ 120 MB. Keine Runtime/WebView-Abhängigkeit. |
| NFR-12 | **Lizenzen:** nur kompatible Open-Source-Abhängigkeiten; Drittanbieter-Hinweise im Programm. |
| NFR-13 | **Drift-Erkennung:** Jede genutzte EA-Schnittstelle wird vom Live-Canary geprüft; Legacy-Ausfall mit erfolgreichem Drop-Detail-Fallback zählt als `ok` mit Hinweis, doppelter Ausfall als Drift. Vollständige Schema-Fingerprint-Diffs und CI sind noch offen; Canary auch ohne Developer-PC auf der Test-VM ausführbar (`--selftest --json`). |
| NFR-14 | **Diagnosierbarkeit:** Jeder Fehler liefert Code, Oma-Text, Handlungsanweisung, technischen Kontext (Endpoint, Status, Content-Type, JSON-Pfad, Body-Snippet) und `report_id`; „Bericht kopieren“ in der UI. |

---

## 12. Teststrategie

### 12.1 Offline-Tests (jeder Commit, schnell, deterministisch)

**Kommando (Linux/Nix, ohne UI):**
`cargo test -p sims4cm-core -p sims4cm-gallery -p sims4cm-store -p sims4cm-tray -p sims4cm-diagnostics -p sims4cm-cli`
`cargo test --workspace` scheitert auf Linux an der UI-Crate (fontconfig/pkg-config), nicht an Fachlogik.

**Stand 21.12.2026: 45 Tests grün** (Core 12, Diagnostics 7, Gallery 14, Store 7, Tray 5, CLI 0). Abgedeckt:
- GUID-/Hash-/Foldername-Berechnung, Protobuf-Roundtrip und Fixture-Form, Dateinamen-/Gruppenlogik, URL-Parser, Pack-Erkennung inkl. Unicode/PE-Unterlauf, Settings-/Pfadnormalisierung, Fehlermapping.
- Galerie-Fallback: `legacy_metadata_or_fallback` mit lokalem Mock-HTTP-Server (Legacy 503 → Drop-Detail 200 → `legacy_from_detail` → `prepare_tray` + Payload/Thumbnails) sowie Doppelfehler mit beiden Ursachen im Fehlerkontext (`crates/gallery/src/fetch.rs`).
- `legacy_from_detail` für Lot/Raum/Haushalt mit synthetischen JSON-Fixtures; Store-Katalog/Pack-Zuordnung, Manifest-Installation mit Backup, Pack-Import aus `<Quelle>/Delta/<CODE>` mit Backup, Update-Tag-Extraktion; Tray-Install/Backup/Restore/Löschen; Mod-Manager und Fehlerprotokoll-Korrelation.
- Pack-Layout: `scan_packs` erkennt `Delta/EP01`, `Delta/GP10`, alte `<Spiel>/<CODE>`-Ordner und `Game/Bin/Packs/SP01`; leere Stubs und Unicode-Ordner werden ignoriert; `pack_dir` liefert `Delta/<CODE>` bzw. legacy `<CODE>`.
- **Lücken:** keine vollständigen echten Golden-Fixtures (`tests/fixtures/` leer), keine Schema-Snapshot-Dateien (`tests/contracts/` leer), keine UI-/Slint-Tests in `cargo test`, keine CI; Tray-Bitgleichheit gegen den JS-Prototyp ist nur teilweise (Roundtrip/Fixture-Form) abgesichert.

### 12.2 Live-Contract-/Canary-Tests (erkennen EA-Änderungen sofort)

- Aufruf: `sims4cm --selftest --json doctor` bzw. `Sims4ContentManager.exe --selftest --json` (auch auf der VM). `--selftest` ist ein globales Flag und beendet den Lauf nach dem Bericht; es gibt kein Cargo-Feature `--features live`.
- Prüft alle genutzten EA-Schnittstellen: Suche, Filter, Detail, Tray-Metadaten (Legacy mit Drop-Detail-Fallback), Payload-CDN, Thumbnail-CDN – inkl. bekannter Test-Slugs und Format-Invarianten.
- **Canary-Alignment seit 20.12.2026:** Legacy-API-Fehler (z. B. HTTP 503) + erfolgreicher Fallback über Drop-Detail + `legacy_from_detail` + `prepare_tray` → `ok` mit Hinweis; nur wenn beide Quellen oder die Encodierung scheitern → breaking Drift.
- **Letzter Live-Lauf (20.12.2026): 6/6 ok, Exit 0** (Suche 5 Treffer, Filter 100 Packs, Detail 8 Bilder/18 Packs, Tray-Metadaten über Fallback, Payload 216.804 B, Thumbnail 37.936 B JPEG). Die Legacy-API antwortete weiterhin mit 503.
- **Schema-Fingerprint / CI / Laufzeit-Canary:** noch offen (siehe §10.2); derzeit keine `tests/contracts/*.json`, kein `.github/workflows`, kein automatischer Lauf in der App.
- **Exit-Codes:** `0` ok, `10` Drift breaking, `11` Netzfehler, `12` Format/Invariante; JSON-Bericht mit `endpoint`, `status`, `content_type`, `schema_path`, `expected`, `actual`, `snippet`, `elapsed_ms`.

### 12.3 Windows-VM & Abnahme
- Testsystem `ssh nico@192.168.122.10`: Windows 10 19044, User `Nico`, **kein Spiel installiert**,
  kein .NET/Node vorinstalliert (bestätigt). Das Spiel ist für die Tests nicht nötig: wir prüfen
  Programm, Pfade, simulierten Tray-Ordner, Netzwerk und Canary.
- Prüfungen auf der VM:
  1. EXE-Start ohne Runtime/WebView (Portabilität, reine Software-Rendering-UI),
  2. Größe (EXE/ZIP) und RAM-Verbrauch,
  3. `--selftest --json` (Canary) und Fehlerbericht-Ausgabe,
  4. Galerie-Suche/Download/„Meine Sachen“ gegen einen angelegten Tray-Ordner
     (`Dokumente\Electronic Arts\The Sims 4\Tray`), inkl. Löschen → Papierkorb, Backup/Restore,
     Duplikate, Spiel-nicht-gefunden-Modus,
  5. Deinstallation = Ordner löschen, keine Reste außerhalb.
- **Test ohne Spiel:** Tray-Dateien per Validator prüfen (Protobuf-Felder, Längen, Thumbnails
  300×200/591×394, Typen, ID-Remapping). Endgültiger In-Game-Test auf dem Spiel-PC des Nutzers.
- **Oma-Test:** manuelles Skript „Person ohne Vorwissen“: Suche → Download → Fertigmeldung →
  „Meine Sachen“ → Löschen, jeweils ohne Hilfe.
- **Abnahmekriterien MVP:** Lot/Haushalt/Raum per Suche und URL installierbar; Vorschaubilder
  in Suche, Detail und „Meine Sachen“ sichtbar (inkl. Offline-Cache); „Meine Sachen“ listet alle
  Inhalte (auch fremde, gekennzeichnet), löscht in den Papierkorb und sichert als ZIP;
  ZIP-Import funktioniert; Canary-Suite grün (6/6, Legacy-Fallback zählt als ok); Oma-Test bestanden;
  auf frischer VM lauffähig; Release ≤ 15 MB. Auto-Update 0.2.2→0.2.3 auf der VM verifiziert.
  Pack-Import aus der kostenlosen EA-Basisinstallation (Delta/<CODE>, ohne Manifest) mit Backup implementiert und auf Windows-VM verifiziert; optionaler Manifest-Download mit lokalem Test-Manifest verifiziert.

---

## 13. Meilensteine / Roadmap

| Phase | Inhalt | Ergebnis |
|---|---|---|
| **P0 – Fundament (umgesetzt)** | Rust-Workspace; UI-Entscheidung Slint (Software-Renderer); `ureq`+`rustls`, `image`, `rusqlite` (bundled), eigener Protobuf-Codec; Canary; Windows-VM-Teststrecke. | Lauffähige EXE, Protokoll-Port bewiesen, Canary 6/6; **Schema-Fingerprints/CI noch offen**. |
| **P1 – MVP Galerie (umgesetzt)** | Suche, Detail, URL-Eingabe, Download + Tray-Builder für **Lot/Haushalt/Raum**, Oma-UI, Vorschaubilder + Cache, Tray-Installer, „Meine Sachen“ (eine Liste inkl. fremder Inhalte, Löschen → Papierkorb, Backup/Restore, ZIP-Import), Pack-Warnung, Fehlermodell + Diagnose-UI. | Nutzbares Programm für den Alltag (0.1.0/0.2.x). |
| **P2 – Komfort & Store (umgesetzt)** | Batch/Queue, Duplikate/Aufräumen, Store-Katalog (Packs + kostenlose Store-Inhalte als Katalog/Link) + Pack-Status + Kauf-Links, Mod-Manager/Fehlerprotokolle, Spielstart-Button, Update-Check. | Voller Galerie-Umfang + Store-Anzeige. |
| **P3 – Pack-Import/Unlocker (RE, umgesetzt)** | Import aller Packs aus der kostenlosen EA-Basisinstallation (`Delta/<CODE>`) mit Backup, ohne Manifest; zusätzlich optionaler Manifest-Download (`--manifest`/`data/packs`/Remote-URL) mit Integritätsprüfung. Automatischer Basis-Download im Tool/Entitlement-Umgehung offen. | Packs kostenlos aus der EA-Basisinstallation übernehmen; optional Manifest-basiert. |
| **P4 – Feinschliff (teilweise)** | Deutsch, Barrierefreiheit, Auto-Update, Doku, Release-ZIP ≤ 15 MB umgesetzt; Englisch, vollständige Schema-Fingerprints, Laufzeit-Canary und täglicher CI-Job offen. | Release 0.2.4; Weg zu 1.0 offen. |

---

## 14. Risiken & Annahmen

| Risiko | Wahrscheinlichkeit | Auswirkung | Gegenmaßnahme |
|---|---|---|---|
| EA ändert/entfernt alte `thesims-api`-Endpunkte | Mittel | Hoch | **Eingetreten (HTTP 503, 20.12.2026):** Drop-Detail-Fallback `legacy_from_detail` (§6.1/§10.3); weitere Fallbacks/Endpoint-Konfiguration; schnelle Updates. |
| Neue Galerie-API ändert Query-/Antwortformat | Mittel | Mittel | Adapter isoliert, Schema-Fingerprint-Vertragstests, Canary 1×/Tag, Endpunkt-Konfiguration. |
| EA-Änderung wird zu spät bemerkt | Mittel | Hoch | Manueller Canary vorhanden (6/6 mit Fallback); CI nightly + App-Selbstprüfung + Schema-Fingerprints sind noch offen. |
| Store-Packs nicht ohne Kauf ladbar / kein Manifest | Mittel | Mittel (nur P3) | Packs sind im kostenlosen Basis-Archiv enthalten und werden per `packs-import` aus `<Spiel>/Delta/<CODE>` übernommen; optional Manifest; P2 bleibt vollwertig. |
| Rechtliche Beanstandung (ToS/Urheberrecht) | Mittel | Mittel | Nur clientseitig, keine Verteilung von Inhalten, Disclaimer, Nutzer entscheidet; Name „Sims 4 Content Manager“ nur beschreibend, kein EA-Logo, Hinweis „inoffiziell“. |
| Protobuf-Portierung weicht ab | Niedrig | Hoch | Byte-Fixtures + Roundtrip-Tests gegen JS-Orakel. |
| Tray-Dateien werden vom Spiel nicht erkannt (lokale Spielversion) | Niedrig | Hoch | In-Game-Test beim Nutzer; Validator; Vergleich mit echtem Galerie-Download. |
| Windows-Pfad-/OneDrive-Sonderfälle | Mittel | Mittel | KnownFolder-API, manuelle Auswahl, VM-Tests. |
| Virenscanner/SmartScreen blockt unsigned EXE | Mittel | Mittel | Signatur (später), Hinweis in Doku, Release über GitHub. |

**Annahmen:** EA-Galerie bleibt ohne Login öffentlich lesbar; Tray-Dateien sind mit
lokalen Sims-4-Installationen kompatibel (Format ist spielintern). Anspruch ist, dass gängige
Installationslayouts funktionieren (Format ist versionsunabhängig, Pack-Unlocker ggf.
spielversionsspezifisch).
Windows-Zielrechner hat Internet; Test-VM `192.168.122.10` ist per SSH erreichbar (bestätigt:
Windows 10 19044, User `Nico`, kein Spiel installiert).

---

## 15. Entscheidungen & offene Punkte

### 15.1 Beschlossen (m00358–m00368)

| Thema | Entscheidung |
|---|---|
| Produktname | **Sims 4 Content Manager** |
| Sprache/Stack | Rust; crate-basierte Architektur; Protobuf eigener Codec + Schema-Walker (kein `prost`) |
| UI-Framework | **Slint** (Software-Renderer) – Entscheidung nach P0-Spike auf der VM, siehe §15.3 |
| Persistenz | **SQLite** (`rusqlite` bundled) mit Migrationen |
| Löschen | Standard **Papierkorb**; endgültig optional in Einstellungen |
| Fremde Tray-Dateien | **Alle in einer Liste**, fremde sichtbar gekennzeichnet |
| Vorschaubilder | Werden geladen, angezeigt und lokal gecacht (Karten, Detail, „Meine Sachen“) |
| Store-Umfang | **Packs (Store-Katalog + EA-Basis-Import + optionaler Manifest-Download) + kostenlose Store-Inhalte (derzeit Katalog/Link)** |
| ZIP-Import | **Ja** – ZIP/Ordner mit Tray-Dateien importieren und verwalten |
| Spielinstallation | Lokale Sims-4-Installation; Anspruch: gängige Installationslayouts funktionieren |
| Update-Check | **Beschlossen (m00391), erweitert 20.12.2026:** 1×/Tag stiller Check über die GitHub-Release-Weiterleitung + Hinweis; seit 0.2.2 Auto-Install per Release-ZIP (Selbst-Austausch nach Beenden) mit Changelog und Repo-Link; zusätzlich Button in den Einstellungen |

### 15.2 Offen

1. **In-Game-Verifikation:** finaler Test der Tray-Dateien auf dem Spiel-PC des Nutzers (Kompatibilität mit lokalen Spielinstallationen) – auf der Test-VM ohne Spiel nicht möglich.
2. **Packs kostenlos:** Import aus der kostenlosen EA-Basisinstallation (`Delta/<CODE>`) ist implementiert und auf der VM verifiziert; kein Manifest nötig. Die EA-Basisinstallation enthält bereits alle Pack-Deltas; ein Tool-interner Basis-Download (EA-Token/Claim) fehlt noch. Der optionale Manifest-Weg bleibt, im Repo liegen aber keine Manifeste (`data/` leer).
3. **Kostenlose Store-Einzelobjekte:** derzeit nur Katalog/Store-Link, noch kein Einzelobjekt-Download.
4. **Test-/Canary-Lücken:** Offline-Fallback-Tests und Canary-Alignment sind ergänzt; vollständige Schema-Snapshots (`tests/contracts/`), echte Golden-Fixtures (`tests/fixtures/`), Laufzeit-Canary, täglicher CI-Job und UI-Automation fehlen weiterhin.

### 15.3 Umsetzungsentscheidungen (autonome Umsetzung 2026-12-17)

| Thema | Entscheidung / Begründung |
|---|---|
| UI-Framework | **Slint** mit `renderer-software`, `backend-winit`, `compat-1-2`. Auf der Windows-10-VM ohne GPU-Treiber gestartet, 24 Karten mit Thumbnails performant, Release-UI-EXE 12,1 MB; egui-Spike (glow/wgpu) war auf der VM nicht robuster. |
| UI-Aufbau | Eine Hauptseite mit sechs Tabs (Galerie, Meine Sachen, Mods, Fehler, Store, Einstellungen), große Schriften/Buttons, Karten mit sichtbarem Vorschaubild. Toolbar in „Meine Sachen“ zweizeilig, damit Labels nicht abgeschnitten werden. Modals schließen per Klick auf den Hintergrund; „Schließen“-Buttons statt nicht darstellbarer `✕`-Glyphe. Die Galerie startet beim Öffnen automatisch eine leere Suche (`do_search(..., false)`), damit sofort Inhalte erscheinen. |
| Detail-Modal | Bilder werden asynchron über den Bild-Cache geladen und in `detail-gallery` inkrementell ersetzt; durchblätterbar per Pfeilen, Klick und Thumbnail-Leiste; Beschreibung, Packs und Paket-Warnung sind scrollbar. |
| Persistenz | SQLite (`rusqlite`, bundled) in `data/library.db` mit automatischen Migrationen; Historie/Aktionen in derselben DB. |
| Paketverwaltung | Alle Tray-Dateien (auch fremde) in einer Liste; fremde Einträge mit Badge „Spiel“ gekennzeichnet. Papierkorb als Standard, endgültig optional. |
| Backup/Restore | ZIP mit Manifest; Import aus ZIP oder Ordner, optional überschreiben. |
| Pack-Import/-Downloader | Bevorzugt Import aller Packs aus der kostenlosen EA-Basisinstallation (`Delta/<CODE>`) ohne Manifest, mit Backup; optional Manifest (`data/packs/<CODE>.json`, Remote-Template oder `--manifest`) mit SHA-256-/Größenprüfung. Ziel: `<Spiel>/Delta/<CODE>` bzw. alt `<Spiel>/<CODE>`. Kein automatischer CDN-/Entitlement-Abgleich. |
| API-Fallback/Canary | `legacy_metadata_or_fallback` in `crates/gallery/src/fetch.rs` nutzt Legacy-API zuerst, bei Fehler Drop-Detail + `legacy_from_detail`; Canary prüft effektive Metadaten + `prepare_tray` und wertet 503+Fallback als `ok` mit Hinweis, doppelten Ausfall/Encode-Fehler als Drift (live 6/6). |
| Offline-Tests | 45 Tests grün (Stand 21.12.2026), inkl. Mock-HTTP-Fallback-End-to-End, Doppelfehler, Delta-Layout/Scan und Pack-Import mit Backup; vollständige Contract-Snapshots, echte Golden-Fixtures, CI und UI-Automation bleiben offen. |
| Update-Check | GitHub-Release-Weiterleitung (ohne API-Ratenlimit) mit HTML-Fallback; 404 (kein Release) gilt als „aktuell“ statt als Fehler. |
| Rechtliches | MIT-Lizenz (`LICENSE`), Disclaimer in `README.md` (inoffiziell, keine Verbindung zu EA/Maxis). |
| Thumbnail-Updates | Bilder werden **inkrementell** nur in der betroffenen Karte bzw. dem betroffenen Store-Eintrag aktualisiert (`update_card_image` / `update_store_image`, Slint `set_row_data`). Ein kompletter Modell-Neuaufbau pro Bild (vorher) ließ die Software-Renderer-UI pro Bild ~2,3 s einfrieren; seitdem erscheinen fertige Bilder sofort einzeln und die UI bleibt bedienbar. 4 parallele Bild-Worker mit `try_recv`-Queue statt blockierendem `recv` unter Mutex. |
| Sortierung | UI-Index 0/1/2 → `date:desc` (Neueste), `favorites:desc` (Beliebteste), `downloads:desc` (Meistgeladen); jeder Chip-Wechsel startet eine neue Suche und setzt `sort-index` für die aktive Markierung. |
| WebP/Store | `image`-Feature `webp` aktiviert; Slint lädt WebP-Vorschaubilder, zusätzlich JPEG-Konvertierungs-Fallback für alte Caches. Literale `\n`/`\r` in Store-Titeln werden bereinigt. |

**Verifikation (Windows-VM `192.168.122.10`, kein Spiel installiert):**
- `--selftest --json`: `overall=ok`, 6/6 Canary-Checks grün (Suche 5 Treffer, Filter 100 Packs, Detail 8 Bilder/18 Packs, Tray-Metadaten über Drop-Detail-Fallback, Payload 216.804 B, Thumbnail JPEG 37.936 B).
- Automatisierte UI-Klicks (geplante Aufgabe `/it`, Fenster relativ): Suche „Weihnachten“ → 24 Ideen mit Thumbnails; Detail-Modal mit Bildern; „Herunterladen“ → Erfolgsmeldung, 4 Tray-Dateien geschrieben; „Meine Sachen“ listet den Inhalt; „Löschen“ → Bestätigung → 4 Dateien im Papierkorb, Liste leer.
- Weitere UI-Flows: Backup „Alles als ZIP sichern“ → 438.234-Byte-ZIP und Erfolgsmeldung; „Kaputte prüfen“ → „1 Inhalte geprüft, 0 mit Auffälligkeiten“.
- CLI auf der VM: Download (9 Dateien), Backup, Löschen → Papierkorb, ZIP-Import, `validate` (`ok: true`), `duplicates` (verwaisten Eintrag erkannt), `history`, `doctor` (Spiel nicht gefunden → Galerie-Modus).
- Offline-Tests (Stand 21.12.2026): `cargo test -p sims4cm-core -p sims4cm-gallery -p sims4cm-store -p sims4cm-tray -p sims4cm-diagnostics -p sims4cm-cli` → 45 Tests grün (Core 12, Diagnostics 7, Gallery 14, Store 7, Tray 5, CLI 0); `cargo test --workspace` scheitert Linux an UI/fontconfig.
- Nachtest 2026-12-17 (Bugfix-Runde): Suche „Weihnachten“ → 24 Ideen mit Thumbnails; Sortier-Chip „Beliebteste“ liefert neue Reihenfolge (Top-Treffer „Schöne Weihnachten“ mit 12069 Likes) und wird aktiv markiert; Store lädt 50 Produkte inklusive WebP-Vorschaubildern; keine „Keine Rückmeldung“-Hänger mehr, 4 Bild-Worker; leerer Galerie-Bildcache füllt sich innerhalb von 2 s (24 Bilder).
- **Stand 21.12.2026 (0.2.4):** `--selftest --json` 6/6 ok, Exit 0, Legacy-API weiterhin 503, Drop-Detail-Fallback aktiv; 45 Offline-Tests grün; Windows-VM: Galerie lädt beim Start sofort, Auto-Update 0.2.2→0.2.3 erfolgreich, Crash/Downloads/Sofortanzeige vom Nutzer bestätigt (m07214). Neu: EA-App-Layout `Delta/<CODE>` erkannt; `packs-import` hat auf der VM EP01 (14 Dateien, 294.559.527 Bytes) aus der EA-Basisinstallation nach `<Ziel>/Delta/EP01` kopiert; alle 119 Pack-Ordner der Basisinstallation sind vorhanden, kein Manifest nötig.
- Größe 0.2.4: UI-EXE 12.841.472 B, CLI 4.151.808 B, Release-ZIP (beide EXEs + README + LICENSE, Deflate) 8.808.429 B ≤ 15 MB (`dist/Sims4ContentManager-0.2.4-windows.zip`), SHA-256 `79c8c1786d2f3ff71183c599e3a8f0db011f68fc2abf60463e650bfff7d718aa`.

---

## 16. Anhang A: Referenz-Implementierung & Repo-Struktur

```
sims4-gallery-downloader/
├─ docs/
│  ├─ FACHKONZEPT.md          ← dieses Dokument
│  └─ screenshots/            ← Galerie/Meine Sachen/Mods (VM-Beispiele)
├─ reference/                 ← JS-Prototyp als Orakel
│  ├─ download.mjs
│  └─ bundle.min.json
├─ Cargo.toml                 ← Rust-Workspace
├─ crates/
│  ├─ core/                   ← Fehlermodell, Settings, Logging, Pfade, Spiel-/Pack-Erkennung, PE
│  ├─ gallery/                ← Suche, Filter, Detail, Resolver, Tray-Metadaten + Drop-Detail-Fallback, Canary
│  ├─ tray/                   ← eigener Protobuf-Codec, Builder, Installer, Library-DB (SQLite)
│  ├─ store/                  ← Store-Katalog, Pack-Status, EA-Basis-Import, Manifest-Downloader, Update-Check
│  ├─ diagnostics/            ← Mod-Manager, Fehlerprotokoll-Auswertung/Korrelation
│  ├─ ui/                     ← Slint-UI + bin `Sims4ContentManager`
│  └─ cli/                    ← bin `sims4cm` (Diagnose, Pack-Install, Update)
├─ tests/
│  ├─ fixtures/               ← derzeit leer; echte Golden-Fixtures geplant
│  └─ contracts/              ← derzeit leer; Schema-Fingerprints (JSON) geplant
├─ data/                      ← derzeit leer; optionale `packs/<CODE>.json`-Manifeste zur Laufzeit
├─ dist/                      ← Release-ZIPs
├─ .github/workflows/         ← noch nicht vorhanden (ci.yml/canary.yml geplant)
├─ README.md
├─ LICENSE
└─ .gitignore
```

**Verifizierte Endpunkte (Stand 2026-12-16):** siehe §6.1 und `README.md`.
**Bekannte Item-Slugs (Testdaten):** Christmas Train `ARZh7dhuQVWca0c6gcf2UQ==`,
Coffee & Arts `csZO/uMcRsOZhcG8ulHRyA==`, Holly Jolly Advent Market `L4YHIu6zTXKdTYV5EDrDAQ==`,
The North Pole `MmvCcBzvQYalV1O7D8jc2g==`, Gingerbread Castle `0aGd2kNCQpCkW/xGuM/TuQ==`.

## 17. Anhang B: Glossar für UI-Texte (Oma-tauglich)

| Technisch | UI-Text |
|---|---|
| Item | Inhalt / Sache |
| Installieren | Herunterladen (und in deine Bibliothek legen) |
| Deinstallieren | Löschen |
| Tray | Sims-4-Ordner (Bibliothek) |
| Required Packs | Dafür brauchst du diese Erweiterungen |
| Queue | Warteschlange / „Wird geladen“ |
| Store Pack | Erweiterung |

## Nachtrag 17.12.2026: UI-Überläufe, Abhängigkeitsabfrage, offene Klärungspunkte

- **Entscheidung UI-Texte:** Buttons/Chips/Badges/Header-Buttons nutzen `overflow: elide`; zu lange Labels in „Meine Sachen“ wurden gekürzt („Löschen (N)“, „Alle auswählen“/„Keine“, „💾 Alles als ZIP“, „💾 Auswahl als ZIP“, „Doppelte“); Store-Buttons heißen „Im Browser“ und „Laden (experimentell)“; feste Höhen für lange Dialoge wurden vergrößert bzw. Texte mit `wrap` + `max-height` + `overflow: elide` begrenzt (Erfolg 480 px, Löschen 390 px, Fehler-Titel/Aktion, Store-Bestätigungsname); die Detail-Warnbox zeigt einen generischen, zweizeiligen Text (54 px) statt variabler Pack-Namensliste; Statusleiste rechts ist auf 440 px begrenzt und elidiert.
- **Entscheidung Abhängigkeitsabfrage:** Vor jedem Download (Karte oder Detail) wird der Detail-Datensatz geladen, um `requiredPacks` gegen die erkannten Packs zu prüfen. Fehlen Packs, erscheint ein Dialog mit Liste (Name, Typ, „Fehlt“), Hinweis und den Optionen „Abbrechen“, „Nur Inhalt laden“, „Packs mitinstallieren“. „Packs mitinstallieren“ installiert die fehlenden Packs nacheinander (bevorzugt aus der lokalen kostenlosen EA-Basisinstallation `Delta/<CODE>`, sonst Manifest; Backup des vorhandenen Pack-Ordners, Fortschritt „Pack i/n: Name“) und startet danach automatisch den Inhalts-Download. Ohne erkannten/gesetzten Spielordner ist der Button deaktiviert und der Dialog erklärt warum. Schlägt eine Pack-Installation fehl (z. B. fehlendes Manifest), bricht die Pack-Kette ab, die Statusleiste meldet den Fehler und der Inhalt wird trotzdem geladen (Fallback), statt den Nutzer ohne Download stehen zu lassen. Nach erfolgreichem Download zeigt der Detail-Button „Nochmal laden (ersetzt nicht)“.
- **VM-Nachweis (Windows 10, Test-VM):** Suchflow mit „Weihnachten“ zeigt 24 Treffer ohne Überlauf; Karten-Download eines nicht installierten Inhalts öffnet den Abhängigkeitsdialog (fehlendes EP05 „The Sims™ 4 Seasons“); mit gesetztem Test-Spielordner und lokalem Test-Manifest `data/packs/EP05.json` installiert „Packs mitinstallieren“ das Pack (1 Datei nach `Game/EP05`) und lädt danach den Inhalt erfolgreich herunter (Erfolgsdialog „Fertig!“). Detailansicht mit fehlendem Pack zeigt die gekürzte Warnbox und Pack-Liste ohne Überlauf; „Meine Sachen“-Toolbar passt in zwei Zeilen. Test-Manifest und Test-Spielordner waren nur lokale VM-Testartefakte.
- **Offene Klärungspunkte (Nutzer m03545):**
  1. Store: Von 50 geladenen Produkten hat nur 1 einen `pack_code` (CLI-Gegenprobe: `50 Produkte, 1 mit packCode, 0 free`). Ursache: `normalize_name` entfernt nur englische Titel-Präfixe („the sims 4“), nicht das deutsche „Die Sims™ 4 …“; dadurch schlägt der Namensabgleich mit dem Pack-Katalog fast überall fehl, und nur ein zufälliger Treffer bekommt einen Code. Zusätzlich fehlen auf GitHub unter `data/packs/` bislang Manifeste (EP05.json → HTTP 404), sodass der experimentelle Pack-Download ohne lokale Manifeste scheitert (jetzt mit Fallback auf reinen Inhalts-Download).
  2. Mod-Manager: lokale Prüfung/Verwaltung ist ohne Downloadquellen machbar (Mods-Ordner scannen: `.package`/`.ts4script`, Größe/Datum/Unterordner, DBPF-Header-Validierung, Duplikate per Hash, Zu-tief-verschachtelt/Warnungen, Aktivieren/Deaktivieren per Umbenennen, Löschen mit Papierkorb/Backup, Suche/Sortierung, optional Backup-ZIP); Downloads/Updates brauchen Quellen (CurseForge/MTS/EA oder manueller Import).
  3. Spielversion: Galerie-Detail-API liefert kein `gameVersion` (`keys: slug, name, description, type, counts, creator, images, typeDetails{roomType,sizeX,sizeZ,priceValue}, favouritesCount, requiredPacks`); `.trayitem` enthält Protobuf-Metadaten (Titel, Beschreibung, Creator, Hashtags, Counts) ohne Spielversion; `.rmi` ist ein JPEG, `.bpi` ist Paket-/Lot-Binary. Eine direkte „benötigte Spielversion“ ist also nicht auslesbar. Möglich ist eine indirekte Prüfung über `requiredPacks` + Tabelle „Pack → Mindest-Spielversion/Release“ gegen die erkannte/gesetzte Spielversion; für Mods gibt es ebenfalls keine zuverlässige Versionsangabe (nur DBPF-Formatversion/Heuristiken).
- **Release:** Auf Wunsch des Nutzers („Bitte release nachher nicht“) noch kein neues Release/ZIP erstellt.

## Nachtrag 17.12.2026 (2): Store-Zuordnung, Mod-Manager, Fehlerprotokolle

- **Store-Zuordnung (Punkt 1):** `normalize_name` entfernt jetzt deutsche/englische Spiel-Präfixe („Die Sims™ 4 …“, „The Sims 4 …“, „Sims 4 …“) und normalisiert `&`→`and`; Pack-Code wird primär aus dem Shop-Slug gezogen (z. B. `/pack/ep05/…`), danach über Alias-Tabelle (u. a. `romantic-garden-stuff`→SP06, `movie-hangout-stuff`→SP05) und schließlich über Slug-/Titel-Substring-Matching (Slug vor Titel, min. 5 Zeichen). Gegenprobe live: 50/50 Store-Produkte erhalten einen Pack-Code (vorher 1/50). Keine illegale Quelle: Packs werden weiterhin nur über die offizielle Store-URL/Manifest experimentell geladen bzw. im Browser geöffnet.
- **Mod-Manager (Punkt 2):** Eigene Crate `sims4cm-diagnostics` (mods.rs): Mods-Ordner wird rekursiv gescannt (`.package`, `.ts4script`, sonstige Dateien), inkl. Größe, Datum, Tiefe, SHA-256, DBPF-/ZIP-Headerprüfung, Duplikatgruppen (gleicher Hash) und Namenskonflikten (gleicher Dateiname, anderer Inhalt, auch `.disabled`), Warnungen (zu tiefe `.ts4script`, >5 Ebenen, unbekannte Endung, ungültiger Header), Aktiv/Deaktiviert-Status (`.disabled`). Aktionen: Aktivieren/Deaktivieren per Umbenennen, Löschen einzeln mit Bestätigung (Papierkorb gemäß Einstellung), Ordner öffnen. Neuer Reiter „Mods“ in der UI mit Kennzahl-Kacheln (Gesamt/Aktiv/Deaktiviert/Package/Skripte/Auffällig/Duplikate/Namenskonflikt), Suche/Filter und Kartenliste. Mods-Ordner: `settings.mods_dir` > `SIMS4_MODS_DIR` > Elternordner des Tray-Ordners / `Mods`; in den Einstellungen überschreibbar.
- **Fehlerprotokolle (Punkt 3):** `sims4cm-diagnostics` (logs.rs) liest lokal `lastException*`, `lastUIException*`, `lastCrash*`, `lastCleanException*` sowie `GameLogs`/`Logs` im Sims-4-Dokumentordner, entfernt XML-Tags, extrahiert Fehlerzeilen/Stacktrace sowie referenzierte Dateipfade, normalisiert sie und gleicht sie gegen die gescannten Mods ab („verdächtige Mods“ = installierte Treffer, „fehlende Dateien“ = nicht installiert). Neuer Reiter „Fehler“ mit Status, Protokollliste, Verdachts-/Fehlanzeige und Detail-Dialog; rein lokal, nichts wird verändert/hochgeladen. Ohne Protokolle erscheint eine beruhigende Leermeldung.
- **Entscheidungen:** (a) Keine automatischen Mod-Downloads eingebaut, da keine legalen/offiziellen Quellen bekannt sind (Nutzer m03901); stattdessen lokale Verwaltung + manuelle Ablage, optional ZIP-Import über „Meine Sachen“ bleibt bestehen. (b) Fehleranalyse ist nur ein lokal berechneter Hinweis, keine Diagnose-Garantie. (c) Neue Diagnose-Crate statt Anbau an `tray`, damit `tray` schlank bleibt. (d) Store-Pack-Zuordnung per Slug hat Vorrang vor Namensmatching, weil Slugs stabil und sprachunabhängig sind.
- **Tests:** `cargo test -p sims4cm-store -p sims4cm-diagnostics` → Store 3 Tests grün (inkl. neuer Zuordnung), Diagnostics 7 Tests grün (4 Mod-, 3 Log-Tests). Windows-Cross-Check `cargo check -p sims4cm-ui --target x86_64-pc-windows-gnu` erfolgreich.
- **Kein neues Release** (Nutzer-Vorgabe „Bitte release nachher nicht“ beibehalten).
- **Windows-Release-Build repariert:** Ursache des fehlgeschlagenen Links war nicht der Linker, sondern `cc` in den Build-Skripten von `ring` und `libsqlite3-sys`: ohne gesetzte Cross-Compiler-Env baute `cc-rs` C-Objekte mit Host-`gcc` (ELF statt PE/COFF), die der MinGW-Linker nicht einbindet. `flake.nix` exportiert jetzt `CC_x86_64_pc_windows_gnu`, `AR_x86_64_pc_windows_gnu` und `CXX_x86_64_pc_windows_gnu`; danach baut `Sims4ContentManager.exe` (12.601.344 B) sauber durch und startet auf der Windows-VM. Header-Buttons wurden kompakter gestaltet (Schrift 16 px, Padding 10 px, Label „Einstellungen“ ohne Zahnrad), damit alle sechs Reiter bei 1000 px Fensterbreite vollständig sichtbar sind. VM-Sichtprüfung: Galerie, Store (50 Produkte, Pack-Codes), Mods (Ordner-Status/Kacheln) und Fehler-Reiter laden; App startet mit dem neuen Build.

## Nachtrag 18.12.2026: Verlauf, Mod-/Fehler-Korrelation, skalierbares Fenster

- **Fenster (Nutzer m04795):** `Window` nutzt `preferred-width/height: 1000/700px` plus `min-width/height: 1000/700px` (Slint erlaubt `width` nicht zusammen mit `min-width`); Callback `width-changed(int)` meldet die reale Breite. Die Galerie berechnet die Spaltenzahl dynamisch (3 unter 1250 px, 4 ab 1250 px, 5 ab 1600 px) und zeigt damit beim Vergrößern mehr Karten; das Mindestmaß bleibt 1000×700. Entscheidung: `GridLayout` wurde verworfen, weil Slint dort keine dynamische `columns`-Property kennt; stattdessen zeilenweise `GalleryRow`-Modelle.
- **Zeitverlauf (Nutzer m04796):** Schema v2 ergänzt `mod_seen` (Pfad, Name, `first_seen`, `last_seen`, `last_enabled`, SHA-256, `missing_at`) und `error_events` (Signatur, `first_seen`, `last_seen`, `occurrences`, Titel, Art, Zusammenfassung, verdächtige/fehlende Dateien, Protokollname). Erster Scan eines Mods loggt `mod_seen`; spätere Scans loggen nur Änderungen (`mod_found`, `mod_enabled`, `mod_disabled`, `mod_changed`, `mod_removed`). Fehlerereignisse werden per Signatur (Protokoll|Art|erste Zeile) dedupliziert; `occurrences` steigt nur bei neuerer Datei-Modifikation, sodass wiederkehrende Fehler sichtbar bleiben. Zusätzlich loggt die UI `pack_install`.
- **Korrelation:** `Library::correlation_hints(ts)` liefert „Kurz zuvor: …“ für Mods, deren `first_seen` innerhalb von 14 Tagen vor dem Fehler liegt, sowie für Installationen/Importe/Pack-Installationen/Mod-Änderungen innerhalb von 3 Tagen vor dem Fehler. Die Hinweise erscheinen in Mod-Karten („zuerst gesehen … · geändert …“), Fehlerkarten und im Detail-Dialog; sie sind bewusst ein Hinweis, keine Diagnosegarantie. Entscheidung: 14 Tage für Mods, weil Mods lange vor dem ersten auffälligen Fehler installiert sein können; 3 Tage für Packs/Installationen, weil diese meist unmittelbar korrelieren. Der Spielverlauf bleibt rein lokal.
- **Mods/Fehler:** Bestehende Reiter aus Nachtrag (2) unverändert; keine illegalen Downloadquellen (Nutzer m03901). Mod-Manager und Fehleranalyse sind rein lokale Verwaltung/Diagnose.
- **Tests:** `nix develop --command cargo test -p sims4cm-tray` → 5 Tests grün, inkl. neuer Tests `mod_history_first_seen_and_correlation` und `error_history_dedupes_and_counts_newer_occurrence`. Windows-Cross-Build `cargo build -p sims4cm-ui --target x86_64-pc-windows-gnu` erfolgreich.
- **README:** Funktionsliste um Mods, Fehlerprotokolle, Zeitverlauf/Korrelation und skalierbares Fenster ergänzt; Benutzung nennt die Reiter.
- **VM-Nachweis (Windows 10, Test-VM, 17.12.2026):** Release `Sims4ContentManager.exe` (12.691.456 B) startet; Fenster startet mit 1000×700 (Client), auf 1274×930 vergrößert zeigt die Galerie nach Suche „Weihnachten“ 24 Treffer in 4 Spalten (bei ≥1600 px sind 5 Spalten implementiert); Mods-Reiter listet 3 lokale Testmods mit „zuerst gesehen … · geändert …“ und Warnhinweisen; Fehler-Reiter liest eine lokale `lastException.txt`, markiert `Testdemo.package` als verdächtig und zeigt „Kurz zuvor: …“-Korrelation. Dabei aufgefallen und behoben: `fmt_ts` formatierte Unix-Zeit in UTC statt Lokalzeit; `sims4cm-tray` nutzt jetzt `chrono::Local` (Test-VM zeigte danach korrekt 23:01 statt 22:01). Test-Artefakte (Mods-Ordner, `lastException.txt`) sind nur VM-lokal.
- **Test-Artefakte:** Test-Mods unter `Documents\Electronic Arts\The Sims 4\Mods\Test\`, Testlog `lastException.txt`; nicht Teil des Repos.

## Nachtrag 18.12.2026 (2): Play-Button, verstecktes Terminal, README-Screenshots

- **Play-Button (Nutzer m05332):** Neuer `HeaderPlayButton` in `crates/ui/ui/app.slint` erscheint nur, wenn `game-exe-found` gesetzt ist. `crates/ui/src/main.rs` prüft `Game/Bin/TS4_x64.exe`, `Game/Bin/TS4.exe` bzw. `TS4_x64.exe` und setzt das Flag aus dem erkannten/gesetzten Spielordner; Klick startet das Spiel direkt per `Command::new(...).spawn()` und meldet „Sims 4 wird gestartet …“ bzw. einen Fehler, wenn kein Spielordner gefunden wurde. Entscheidung: Play-Button bleibt bei fehlendem Spiel ausgeblendet, statt einen deaktivierten Button zu zeigen, weil der Galerie-Modus auch ohne Spiel vollständig funktioniert.
- **Verstecktes Terminal (Nutzer m05352):** `crates/ui/src/main.rs` trägt `#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]`; der Windows-Release-Start öffnet damit kein zusätzliches Konsolenfenster mehr. Die CLI `sims4cm.exe` bleibt unverändert eine Konsolenanwendung.
- **Screenshots (Nutzer m05376):** Drei clientgecropte PNGs aus der Windows-Test-VM liegen unter `docs/screenshots/`: `galerie.png` (Suche „Weihnachten“, 24 Treffer in 4 Spalten), `meine-sachen.png` (4 installierte Inhalte) und `mods.png` (4 Mods: 3 aktiv, 1 deaktiviert, 0 auffällig). Die README enthält einen Screenshot-Abschnitt am Anfang; die Bilder zeigen Beispieldaten aus der Test-VM. Entscheidung: Aufnahme bei 1274×930, weil dann 4 Galerie-Karten pro Zeile sichtbar sind und der Play-Button noch gut ins Header-Layout passt; ein separater Store-Screenshot wurde verworfen, weil der Tab-Klick im GUI-Automationslauf nicht zuverlässig den Fokus erhielt und die drei Kernreiter aussagekräftiger sind.
- **VM-Nachweis Play-Button/Release-Build (18.12.2026):** Mit einem Fake-Spielordner `C:\SimsTest\Game\Bin\TS4_x64.exe` (Kopie von `whoami.exe`) ist der Play-Button sichtbar, der Klick setzt die Statusmeldung „Sims 4 wird gestartet …“; die EXE startet ohne Konsolenfenster. In der Test-VM wurden dafür die Test-Mods `Testdemo.package`, `Testoff.package.disabled`, `Testscript.ts4script` aus dem Mods-Root gelöscht und Beispiel-Mods unter `Mods\Beispiele` angelegt; alles nur VM-lokal.
- **Release:** Build `Sims4ContentManager.exe` 12.702.720 B, `sims4cm.exe` 4.117.504 B. Screenshots, README und Nachtrag sind committet/gepusht; Release `v0.1.0` veröffentlicht unter https://github.com/Nick768/sims4-content-manager/releases/tag/v0.1.0 mit `Sims4ContentManager-0.1.0-windows.zip` (8.766.467 B, SHA-256 `002b7f0a00b42c500a5e3a5cc3f49b201504ac35032202a53c261e578596d57a`).

## Nachtrag 18.12.2026 (3): Pfad-/Ordner-/Dark-Mode-Fixes, Release 0.2.0

- **Store-Pfad (Nutzer m05527/m05556, aktualisiert 21.12.2026):** `scan_packs` scannt das aktuelle Layout `<Spielordner>\Delta\<CODE>`, die alte Ablage `<Spielordner>\<CODE>` und `Game\Bin\Packs`; Ordner ohne Inhalt zählen nicht. Die Store-Seite bekommt den erkannten/gesetzten Spielordner aus `settings.game_dir` bzw. `game.install_dir` (nicht mehr den Dokumente-Ordner) und zeigt in der Statuszeile `Packs im Spielordner: <Pfad>` bzw. einen Hinweis, wenn kein Spielordner erkannt wurde. Ist die Store-Seite beim Eintreffen der Spielerkennung bereits offen, wird sie automatisch aktualisiert. `data\packs` bleibt ausschließlich für optionale Pack-Manifeste zuständig.
- **Dark-Mode-Textfelder:** Die Slint-Oberfläche setzt in `App.init` explizit `Palette.color-scheme = ColorScheme.light`. Damit bleiben nativen `LineEdit`-Felder auch bei Windows-Dark-Mode weiß mit dunkler Schrift (vorher dunkle Felder mit dunklem Text). Die eigene helle Farbwelt (`Theme`) bleibt unverändert.
- **Kein CMD-Flackern mehr:** Neue Core-Funktion `hide_console_window` setzt unter Windows `CREATE_NO_WINDOW` (`0x0800_0000`). Sie wird für interne Aufrufe von `reg query`, `tasklist`, `ps`, `cmd /C start` (Store-Links) und `explorer` (Ordner öffnen) verwendet. Die GUI bleibt `windows_subsystem = "windows"`.
- **Pfadnormalisierung:** `normalize_path`/`normalize_path_for` vereinheitlichen Windows-Pfade auf Backslashes, kollabieren doppelte Trennzeichen und entfernen Trailing-Backslashes außer bei Laufwerkswurzeln. Angewendet auf Einstellungen (Laden/Speichern), `AppPaths`, Tray-/Mods-/Doku-Erkennung, `pack_dir`, Spiel-Ordnervorschläge und UI-Auswahl; UI-Eingaben mit `/` werden vor dem Speichern normalisiert. `SystemDrive`-Wurzel wird korrekt als `C:\` statt `C:/` gebildet (behebt den Windows-Pfadrekursions-/Anzeigefehler). Die Settings-Tests prüfen die Normalisierung.
- **Deutsche/englische Ordnererkennung:** Die Dokumentsuche verwendet `Die Sims 4` und `The Sims 4` (Reihenfolge je Systemsprache über `GetUserDefaultUILanguage`, Deutsch bei `(lang & 0x03ff) == 0x07`; für Tests über `GameEnv.german_locale` überschreibbar), prüft Registry-Personal-Pfad und `Documents`/`OneDrive\Documents`/`OneDrive\Dokumente`. Die Spielsuche prüft zusätzlich Registry-Keys und Standardpfade mit beiden Namen (inkl. Origin/EA/Steam/Games). Ein explizit gesetzter Pfad in den Einstellungen hat weiterhin Vorrang und wird normalisiert.
- **Tests:** `cargo test -p sims4cm-core` → 11 Tests grün (u. a. `pack_dir_is_in_game_folder`, `detect_german_docs_folder`, erweiterter Pack-Scan); weitere Pakete (gallery 7, store 11, tray 3, diagnostics 5, cli 0) grün. Windows-Cross-Check `cargo check -p sims4cm-ui --target x86_64-pc-windows-gnu` erfolgreich.
- **VM-Nachweis (Windows 10, Deutsch, Test-VM 18.12.2026):**
  - Store mit gesetztem Spielordner `C:\SimsTest`: Statuszeile „50 Produkte geladen. Packs im Spielordner: C:\SimsTest“ (vorher fälschlich `C:\Users\Nico\data\packs`).
  - Settings bei Windows-Dark-Mode: Tray-/Mods-Eingabefelder weiß mit dunkler Schrift; Pfade mit Backslashes (`C:\Users\Nico\Documents\Electronic Arts\The Sims 4\Tray`).
  - Deutsche Ordner: Dokumente-Ordner in `Die Sims 4` umbenannt, Testspiel nach `C:\Games\Die Sims 4` verschoben und `EP05`-Testordner angelegt, `settings.json` geleert. Die App erkennt automatisch `C:\Users\Nico\Documents\Electronic Arts\Die Sims 4\Tray` und `...\Die Sims 4\Mods`, den Spielordner `C:\Games\Die Sims 4` mit `Packs: 1`, die installierte Version aus `C:\Games\Die Sims 4\Game\Bin\TS4_x64.exe` und meldet in der Store-Statuszeile „Packs im Spielordner: C:\Games\Die Sims 4“. Alle Pfade erscheinen mit Backslashes. Testordner/-dateien sind nur VM-lokal.
- **Release 0.2.0:** Version in `Cargo.toml` und Slint-Standardanzeige auf `0.2.0` erhöht. Build `Sims4ContentManager.exe` 12.708.352 B, `sims4cm.exe` 4.122.112 B; `dist/Sims4ContentManager-0.2.0-windows.zip` 8.771.542 B, SHA-256 `5174862d8386d4ed60f09daf783e67e0c4788dde6ec14c49cac0fcd7a0790db7`. Veröffentlicht unter https://github.com/Nick768/sims4-content-manager/releases/tag/v0.2.0.
- **Hinweis Build:** Der Windows-Cross-Link benötigt weiterhin das leere `libpthread.a` (`RUSTFLAGS='-L native=/tmp/pth'`), weil das Nix-MinGW-Sysroot die Bibliothek nicht mitliefert; Inhalt siehe frühere Nachtraege.

## Nachtrag 19.12.2026: Update-Check über GitHub-API-Ratenlimit behoben (0.2.1)

- **Ursache des Update-Fehlers:** `check_update` fragte die unauthentifizierte GitHub-API `https://api.github.com/repos/Nick768/sims4-content-manager/releases/latest` ab. GitHub begrenzt unauthentifizierte API-Aufrufe auf 60 pro Stunde und IP; bei ausgeschöpftem Kontingent antwortet die API mit HTTP 403 (`API rate limit exceeded`, Header `x-ratelimit-limit: 60`, `x-ratelimit-remaining: 0`). Der `HttpClient` behandelt 403 als nicht wiederholbar und meldet `[E-NET-002] Die Galerie hat mit einem Fehler geantwortet – HTTP 403 für .../releases/latest`. Reproduziert per `curl` (403, Reset 23:20 UTC) und in der Windows-VM per `sims4cm.exe update` (gleicher Fehler); die VM teilt sich die öffentliche IP mit dem Host. Kein EA-/TLS-/Rechteproblem, sondern das GitHub-API-Ratenlimit.
- **Lösung:** Der Update-Check nutzt jetzt die Web-Weiterleitung `https://github.com/Nick768/sims4-content-manager/releases/latest` (ohne API-Limit). `HttpClient` speichert in `HttpResponse.url` die finale URL nach Redirects (`ureq::Response::get_url()`); daraus wird der Tag (`/releases/tag/v0.2.1`) gelesen. Zusätzlicher HTML-Fallback sucht den ersten echten `/releases/tag/<tag>`-Link. `UpdateInfo.notes/published_at` bleiben leer (werden in der UI nicht verwendet); `version_is_newer` und der Link zur Release-Seite funktionieren unverändert. `endpoints.update_url` zeigt auf die neue Web-URL; 404 (noch kein Release) bleibt kein Fehler.
- **Tests:** Neue Unit-Tests `release_tag_extraction` (Redirect-URL, HTML-Fallback inkl. `*name`-Link) und bestehende Store-/Core-Tests grün (Store 4, Core 11). Live-Gegenprobe auf Linux und in der Windows-VM mit `sims4cm.exe update`: „Version 0.2.0 verfügbar (neuer: false): https://github.com/Nick768/sims4-content-manager/releases/tag/v0.2.0“ (Version 0.2.1 erkennt v0.2.0 korrekt als nicht neuer).
- **Release 0.2.1:** Version in `Cargo.toml` und Slint auf `0.2.1`; `Sims4ContentManager.exe` 12.711.424 B, `sims4cm.exe` 4.126.208 B; `dist/Sims4ContentManager-0.2.1-windows.zip` 8.775.333 B, SHA-256 `3ac9be6b6fdafbea57745d490e0d370c435b9afba53e55ad6d0cb986e6bf6e72`; veröffentlicht unter https://github.com/Nick768/sims4-content-manager/releases/tag/v0.2.1.
- **Hinweis:** Bereits installierte 0.2.0-Versionen nutzen noch die API; nach Ratenlimit-Reset funktioniert deren Check wieder, dauerhaft behoben ist es ab 0.2.1.

## 10.5 Release- und Commit-Konventionen

- **Commits:** Deutsch, kurz und beschreibend im Format `<Bereich>: <Was und warum>` (z. B. `ui: Detail-Galerie und kopierbare Fehlerdetails` oder `core: Pack-Scan Unicode-sicher`); ein Thema pro Commit, keine Mischung aus Refactoring und Feature. Release-Commits enden mit `; Release X.Y.Z` (z. B. `Pfad-, Ordner- und Dark-Mode-Fixes; Release 0.2.0`). Vor jedem Commit müssen die Offline-Tests grün sein; vor einem Release zusätzlich Cross-Build, VM-Start/Update-Check und ein sauberer Arbeitsbaum.
- **Versionierung:** SemVer `MAJOR.MINOR.PATCH` in `Cargo.toml` (Workspace) und in `crates/ui/ui/app.slint` (`app-version`) gemeinsam erhöhen; die Version wird über `env!("CARGO_PKG_VERSION")` in Update-Vergleich, CLI und UI-Anzeige verwendet.
- **Release-Build:** `nix develop` (setzt MinGW-Linker und `CC_*`-Cross-Compiler), dann `RUSTFLAGS="-L native=/tmp/pth" cargo build --release --target x86_64-pc-windows-gnu -p sims4cm-ui -p sims4cm-cli` (leeres `libpthread.a` im Nix-Sysroot-Workaround). Ergebnis: `Sims4ContentManager.exe` und `sims4cm.exe`.
- **Release-Asset:** Tag `vX.Y.Z`; ZIP `dist/Sims4ContentManager-X.Y.Z-windows.zip` mit genau `Sims4ContentManager.exe`, `sims4cm.exe`, `README.md`, `LICENSE` (Deflate, ≤ 15 MB). Größen und SHA-256 des ZIPs werden im zugehörigen FK-Nachtrag festgehalten.
- **Veröffentlichung:** Änderungen + FK-Nachtrag + README + Version committen, Tag `vX.Y.Z` setzen, pushen, dann `gh release create vX.Y.Z dist/Sims4ContentManager-X.Y.Z-windows.zip --title "vX.Y.Z" --notes "<Kurz-Changelog>"`. Die Release-Notes fassen die Nutzeränderungen, Fixes und ggf. bekannte Einschränkungen zusammen; das Changelog wird auch in der App aus der Release-Seite gelesen. Kein Auto-Publish ohne vorherige Tests.

## Nachtrag 20.12.2026: Stabilitäts-, UI- und Update-Fixes (0.2.2)

- **Anlass (Nutzer m06014/m06058/m06073):** (1) Info-Popup ließ sich nicht durch die Bilder klicken und schloss bei jedem Klick; (2) Downloads scheiterten mit HTTP 503; (3) Crash beim Setzen des Spielordners ohne Log; (4) Fehler-Popup zeigte lange Texte nicht vollständig und war nicht kopierbar; (5) Auto-Updater sollte wirklich installieren, Changelog und Repo-Link zeigen; (6) Release-/Commit-Konventionen im FK fehlten (jetzt §10.5).
- **503-Fallback (`crates/gallery/src/fetch.rs`, `crates/gallery/src/tray.rs`):** Die alte Tray-Metadaten-API `https://thesims-api.ea.com/api/gallery/v1/sims/{slug}` antwortete live mit HTTP 503 (`Service Unavailable - DNS failure`), während die Drop-Detail-API `200` lieferte. `download_item` versucht weiter zuerst die Legacy-API, fällt bei Fehlern aber auf `item_detail` + `legacy_from_detail` zurück (mappt Typ, Name, Beschreibung, Creator, Zähler, Haushaltsmitglieder, Raum-/Grundstücksdaten aus `typeDetails` auf das TrayMetadata-Format). Scheitern beide Wege, enthält die Fehlermeldung Legacy- und Fallback-Ursache sowie den Slug. Der Canary prüft die Legacy-API weiterhin direkt und meldet den 503 als nicht-breaking Drift (5/6, Exit 12) – der Download-Pfad ist davon durch den Fallback entkoppelt.
- **Crash beim Pack-Scan / Panic-Logging (`crates/core/src/game.rs`, `crates/core/src/pe.rs`, `crates/core/src/logging.rs`):** `is_pack_code` schnitt den Ordnernamen per Byte (`&s[..2]`) und konnte bei mehrbytigen Zeichen am Namensanfang panicken (`byte index 2 is not a char boundary`) – genau der neu erreichte Codepfad seit dem Pack-Scan. Neu: Unicode-sichere Zeichenprüfung (`EP/GP/SP/FP` + mind. eine ASCII-Ziffer, case-insensitive) und Test `scan_packs_survives_non_ascii_dirs` (u. a. `Дополнения`, `€Extra`, `Game/Bin/Packs/GP02`). Zusätzlich `pe_file_version` gegen Längen-Unterlauf abgesichert (`data_off >= bytes.len()`) und globaler Panic-Hook `install_panic_logger` in UI und CLI: schreibt „PANIC … (Datei:Zeile:Spalte)“ nach `<App-Root>/logs/sims4cm.log`. **Einschränkung:** Der Crash ist nicht sicher reproduziert; bei reinen ASCII-Packordnern greift der Byte-Slice-Panic nicht. Das Panic-Log nennt bei Wiederholung die exakte Stelle.
- **Detail-Popup (`crates/ui/ui/app.slint`, `crates/ui/src/main.rs`):** Hintergrund-TouchArea lag über dem Panel und schloss bei jedem Klick; jetzt absorbieren Overlay/Panel Klicks, Navigation (Pfeile, Klick auf Bild, Thumbnail-Leiste, `1 / N`-Zähler, Wrap-around) ist über `detail-gallery`/`detail-image-index` und Callbacks `detail-prev`/`detail-next`/`detail-select-image` angebunden; Bilder werden inkrementell im Modell ersetzt.
- **Fehler-Popup (`crates/ui/ui/app.slint`, `crates/ui/src/main.rs`):** Lange Meldungen/Stacktraces sind im Detail-Popup scrollbar und vollständig per Wortumbruch lesbar; Button „📋 Details kopieren“ nutzt die vorhandene Zwischenablage-Funktion mit `log-detail-details`. Zusätzlich werden Zusammenfassung, verdächtige Mods, fehlende Dateien und Korrelation im Detail angezeigt.
- **Auto-Update (`crates/store/src/lib.rs`, `crates/ui/src/worker.rs`, `crates/ui/src/main.rs`, `app.slint`):** `check_update` liest weiterhin die Web-Weiterleitung ohne API-Ratenlimit und extrahiert nun Changelog (`notes`), Asset-URL (`Sims4ContentManager-X.Y.Z-windows.zip` über Release-HTML bzw. Download-Fallback), Version/Datum. Die UI zeigt „Neu in Version …“, Changelog, „Update installieren“ und „Repository öffnen“. `prepare_update` lädt das ZIP, entpackt `ui.bin`/`cli.bin` unabhängig von EXE-Namen in `%TEMP%\Sims4ContentManager-update-<pid>\files`, erzeugt `update.cmd` bzw. `update.sh`, startet das Skript losgelöst und beendet die App; das Skript wartet auf das Prozessende, ersetzt die tatsächliche `current_exe` (auch umbenannt/Portable-Pfad mit Leerzeichen), aktualisiert optional die CLI-Nachbardatei und startet die neue EXE. Schlägt der Austausch fehl, bleibt die alte Version liegen. CLI `sims4cm update` zeigt zusätzlich Download-URL und Changelog. `repo_base_from_url` u. a. aus Update-URL abgeleitet; feste EXE-Namen in Skripten entfernt, Tests mit neutralen Pfaden (`TestUser`, `D:\Portable Apps\…\MeinSimsTool.exe`, `assert!(!script.contains("Nico"))`).
- **Tests/Verifikation:** `cargo test -p sims4cm-core -p sims4cm-gallery -p sims4cm-store -p sims4cm-tray -p sims4cm-diagnostics -p sims4cm-cli` → 42 Tests grün (Core 12, Gallery 12, Store 6, Tray 5, Diagnostics 7, CLI 0). Windows-Cross-Build `Sims4ContentManager.exe` + `sims4cm.exe` erfolgreich. VM (Windows 10, `192.168.122.10`): neue UI-EXE startet; `sims4cm.exe update` liefert Version 0.2.1 inkl. Changelog und Asset-URL; `--selftest --json` 5/6 wegen bekanntem Legacy-503 (nicht-breaking). README um Detail-Galerie, kopierbare Fehlerdetails, Auto-Update und Panic-Log ergänzt.
- **Release 0.2.2:** Version in `Cargo.toml` und Slint auf `0.2.2`; `Sims4ContentManager.exe` 12.831.232 B, `sims4cm.exe` 4.141.056 B; `dist/Sims4ContentManager-0.2.2-windows.zip` 8.828.375 B, SHA-256 `68b6458cdd3725081b2f50c53bc60665dee2cc8f723a524f286b4d5e58f12cc8`; veröffentlicht unter https://github.com/Nick768/sims4-content-manager/releases/tag/v0.2.2.
- **Hinweis:** Größe der UI-EXE liegt mit 12,83 MB (dezimal) leicht über der ursprünglichen 12-MB-Zielmarke (12 MiB = 12,58 MB), das Release-ZIP bleibt mit 8,80 MB deutlich unter 15 MB.

## Nachtrag 20.12.2026 (2): Galerie-Inhalte sofort beim Start, Release 0.2.3

- **Anlass (Nutzer m06968):** Beim Start der EXE blieb die Galerie leer, bis man „Suchen“ klickte oder den Reiter wechselte.
- **Ursache:** Der Galerie-Reiter wird beim Start initial angezeigt; der `nav`-Callback (der bei leerer Galerie eine Suche startet) feuert dabei nicht, und die Startdiagnose sendete zwar Scan/Game/Filter/Store, aber keinen `Cmd::Search`.
- **Fix (`crates/ui/src/main.rs`):** Die Startdiagnose ruft jetzt direkt `do_search(&ui, &mut s, false)` auf (leerer Suchbegriff = aktuelle Galerie-Inhalte). Der `nav`-Callback startet nur noch dann eine Suche, wenn `!ui.get_searching()` ist, damit ein Reiterwechsel während des initialen Ladens keine Doppelanfrage auslöst.
- **Verifikation:** `cargo test -p sims4cm-core -p sims4cm-gallery -p sims4cm-store -p sims4cm-tray -p sims4cm-diagnostics -p sims4cm-cli` grün; Windows-Cross-Build erfolgreich. Windows-VM (`ssh nico@192.168.122.10`): neue EXE in `C:\Users\Nico\test23` gestartet, nach 10 s ohne Klick liegen drei Galerie-Karten („The Portsmouth Promenade“, „Giardino Grandioso“, „Kaylee Durham“) mit Bildern vor (`v23_initial.png`).
- **Release 0.2.3:** Version in `Cargo.toml` und Slint auf `0.2.3`; `Sims4ContentManager.exe` 12.830.208 B, `sims4cm.exe` 4.141.056 B; `dist/Sims4ContentManager-0.2.3-windows.zip` 8.826.813 B, SHA-256 `8af89a55ae8b0e2c6ba2da057bf439d0cf2dc4d1b7c7f5cc0e055e0e064d93ec`; veröffentlicht unter https://github.com/Nick768/sims4-content-manager/releases/tag/v0.2.3.
- **Auto-Update-Test (20.12.2026):** bestanden. Sauberes Verzeichnis `C:\Users\Nico\updtest` mit 0.2.2 aus dem Release-ZIP; Einstellungen → „Nach Updates suchen“ → „Update installieren“. Ergebnis: `Sims4ContentManager.exe` 12.831.232 B → 12.830.208 B (0.2.3), `sims4cm.exe` 4.141.056 B, neuer Prozess (PID 4312) mit Fenster (HWND 787220) gestartet; Startseite zeigt sofort 4 gefundene Spielinhalte und Galerie-Karten. Der zuvor beobachtete „kein Fenster“-Eindruck beim Test im Hauptprofil war ein Messartefakt (SSH-`MainWindowHandle` 0 und PowerShell-Konsole im Vordergrund); im interaktiven Task-Test war das Fenster sichtbar.

## Nachtrag 20.12.2026 (3): FK-Abgleich, Fallback-Tests, Canary-Alignment

- **Anlass (Nutzer m07217):** (1) FK an einigen Stellen nicht aktuell; (2) Tests nach API-Fallback prüfen; (3) Stand Pack-Download ohne Manifest klären.
- **API-Fallback & Canary:** `legacy_metadata_or_fallback` in `crates/gallery/src/fetch.rs`; `download_item` und Canary nutzen ihn. Canary prüft effektive Tray-Metadaten + `prepare_tray`: Legacy 503 + Drop-Detail-Fallback = ok mit Hinweis; beide Quellen/Encode kaputt = Drift. Live-Lauf 20.12.2026: **6/6 ok, Exit 0**.
- **Tests:** `crates/gallery/src/fetch.rs` Mock-Server-Tests für 503→Detail→Payload/Thumbnails und Doppelfehler; `cargo test -p sims4cm-gallery` 14 grün; vollständiger Offline-Lauf (ohne UI) 44 Tests grün (Core 12, Diagnostics 7, Gallery 14, Store 6, Tray 5, CLI 0). `--features live` existiert nicht; Live-Canary ist `sims4cm --selftest --json doctor` / UI `--selftest`; Schema-Snapshots, echte Golden-Fixtures, Laufzeit-Canary und CI bleiben offen.
- **Packs ohne Manifest:** `install_pack_from_manifest` sucht `--manifest` → `data/packs/<CODE>.json` → Remote-Template `https://raw.githubusercontent.com/Nick768/sims4-content-manager/main/data/packs/{code}.json`; im Repo keine Manifeste, Remote-Aufruf 404. **Ohne Manifest derzeit kein Pack-Download** (klare Fehlermeldung); kein automatischer CDN-/Entitlement-Abgleich. UI-Abhängigkeitsdialog fällt bei Pack-Fehler auf reinen Inhalts-Download zurück. Manifestformat, Backup, Integritätsprüfung und Ziel `<Spielordner>/<CODE>` sind implementiert; automatische Manifest-/Entitlement-Ermittlung bleibt offen.
- **FK:** Header, Vision, Abgrenzung, UCs, §6.1–6.5, §7–§16, Risiken und offene Punkte auf Release 0.2.3 aktualisiert; historische Nachträge 0.2.2 (Canary 5/6) bleiben als Zeitstand stehen, aktueller Stand ist 6/6 mit Fallback. Alle fünf Release-ZIPs wurden mit bereinigtem README neu gepackt und hochgeladen; Größen/Hashes in §17/§18 sind aktualisiert.

## Nachtrag 21.12.2026 (1): Packs ohne Manifest – EA-Basisinstallation und `packs-import`
- **Anlass (Nutzer m07217/m07517/m08458):** Stand klären, ob Packs ohne Manifest kostenlos ladbar sind, und FK aktualisieren.
- **Befund:** Die kostenlose EA-Basisinstallation von Die Sims 4 (über EA App/Claim) lädt ein 26,37-GB-Paket, in dem bereits **alle Pack-Deltas** enthalten sind. Die EA App entpackt sie nach `<Spiel>/Delta/<CODE>`; auf der Test-VM waren alle 119 vorhandenen Pack-Ordner (EP01–EP21, GP01–GP12, SP01–SP87, FP01; Delta insgesamt ca. 6,67 GB) vorhanden. Pack-Downloads brauchen daher kein Manifest: entweder die EA-Basisinstallation nutzen und die Packs übernehmen, oder das Basis-Archiv (ZIP64, ca. 27,27 GB, Range-fähig) mit EA-Token/`downloadUrl` laden und die `Delta/<CODE>`-Einträge extrahieren. Einzelne Packs sind nicht gratis (`grantEntitlement` für EP01 liefert `VAULT`-Fehler); im Basis-Archiv sind sie trotzdem enthalten.
- **Code:** `crates/core/src/game.rs`: `scan_packs` erkennt jetzt `Delta/<CODE>` (aktuelles EA-App-Layout), legacy `<Spiel>/<CODE>` und `Game/Bin/Packs/<CODE>`; `pack_dir` liefert `Delta/<CODE>` (bei vorhandenem legacy `<CODE>`-Ordner diesen). `crates/store/src/lib.rs`: `import_pack_from_install(source_game_dir, data_dir, game_dir, code)` und `import_all_packs_from_install(...)` kopieren `<Quelle>/Delta/<CODE>` nach `<Ziel>/Delta/<CODE>`, erstellen bei vorhandenem Zielordner ein ZIP-Backup in `data/backups/`, melden Dateien/Bytes/Ziel. **Kein Manifest, kein Netzwerk, kein EA-Login im Tool nötig.**
- **UI/CLI:** Store-Tab-Button „📦 Packs aus EA-App übernehmen“ nutzt die Standard-EA-Basisinstallation (`%ProgramFiles%\EA Games\The Sims 4` usw.) und den eingestellten Spielordner. CLI: `sims4cm packs-import --source "C:\Program Files\EA Games\The Sims 4" --game "D:\Spiel" [EP01 GP05 ...]` (ohne Codes = alle). Der Manifest-Weg bleibt optional (`pack-install EP01 --manifest EP01.json` bzw. `data/packs/<CODE>.json`), ist aber nicht mehr Voraussetzung.
- **Tests:** `cargo test -p sims4cm-core -p sims4cm-store -p sims4cm-cli`: 12 Core + 7 Store + 0 CLI grün; neuer Store-Test prüft Import aus `Delta/EP99`, Backup und `import_all_packs_from_install`. Windows-VM-Test: `sims4cm.exe packs-import --source "C:\Program Files\EA Games\The Sims 4" --game C:\Users\Nico\fakegame2 EP01` → 14 Dateien, 294.559.527 Bytes nach `fakegame2\Delta\EP01`, Exit 0.
- **Grenzen:** Tool-interner Basis-Archiv-Download (EA-Token/Claim) und Entitlement-Umgehung sind nicht implementiert; Voraussetzung ist eine vorhandene kostenlose EA-Basisinstallation (oder ein entpacktes Basis-Archiv). Der Import kopiert die Pack-Deltas; in einer Crack-/Unlocker-Umgebung müssen die Packs ggf. noch über den Unlocker aktiviert werden. Die alten Manifest-Aussagen in früheren Nachträgen bleiben Zeitstand; aktuell gilt dieser Nachtrag.
- **Release 0.2.4 (21.12.2026):** Version in `Cargo.toml`/Slint auf 0.2.4; Store-Import-Button und „Packs mitinstallieren“ nutzen die EA-Basisinstallation automatisch. Offline-Tests: **45 grün** (Core 12, Diagnostics 7, Gallery 14, Store 7, Tray 5, CLI 0). Windows-Build: `Sims4ContentManager.exe` 12.841.472 B, `sims4cm.exe` 4.151.808 B; `dist/Sims4ContentManager-0.2.4-windows.zip` 8.808.429 B, SHA-256 `79c8c1786d2f3ff71183c599e3a8f0db011f68fc2abf60463e650bfff7d718aa`; Release https://github.com/Nick768/sims4-content-manager/releases/tag/v0.2.4. Der neue Store-Button ist im Release enthalten; der CLI-Import wurde auf der VM mit EP01 (14 Dateien, 294.559.527 Bytes) verifiziert.
