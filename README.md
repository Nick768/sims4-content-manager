# Sims 4 Content Manager – Fachkonzept & Prototyp

Öffentliches Repo: https://github.com/Nick768/sims4-content-manager

Dieses Repo enthält den funktionierenden CLI-Prototypen zum Herunterladen von
Galerie-Inhalten (Lots, Haushalte, Räume) als Sims-4-Tray-Dateien und das
Fachkonzept für das portable Windows-Programm.

- **[Fachkonzept](docs/FACHKONZEPT.md)** – Zielbild, Anforderungen, Architektur (Rust),
  UI, Store/Pack-Unlocker, Fehler-/Drift-Erkennung, Teststrategie, Roadmap.
- **[reference/](reference/)** – JS-Prototyp (`download.mjs`) und Protobuf-Schema
  (`bundle.min.json`) als Referenz/Orakel für die Rust-Portierung.

## Prototyp benutzen

```bash
cd reference
node download.mjs --search "Christmas Train" --creator BunnyKarli
node download.mjs --slug "ARZh7dhuQVWca0c6gcf2UQ==" --out ./out   # --folder = entpackt
```

Installation im Spiel: Dateien/ZIP-Inhalt nach `Dokumente\Electronic Arts\The Sims 4\Tray`.
Danach im Spiel: Galerie → Meine Bibliothek.

## Reverse-engineerte Endpunkte (Stand 12/2026)

- Suche: `GET https://drop-api.ea.com/ugx/the-sims-4/list-items?locale=en&search=<q>`
- Filter: `GET https://drop-api.ea.com/ugx/the-sims-4/filters?locale=de`
- Detail: `GET https://drop-api.ea.com/ugx/the-sims-4/item/{urlenc(slug)}`
- Tray-Metadaten: `GET https://thesims-api.ea.com/api/gallery/v1/sims/{urlenc(slug)}`
- Payload: `GET http://sims4cdn.ea.com/content-prod.ts4/prod/{folder}/{GUID}.dat`
- Thumbnails: `https://athena.thesims.com/v2/images/{type-1}/{folder}/{GUID}/{NN}.jpg`

Details, Formate und Regeln: siehe `docs/FACHKONZEPT.md` §6 und `reference/download.mjs`.
