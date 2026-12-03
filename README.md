# ImageStudio

Lokale Fotobearbeitung und -verwaltung für Windows (Rust + Tauri 2 + Svelte 5, GPU-Pipeline über WebGL2).

## Starten

```bash
npm install
npm run tauri dev      # Entwicklung (Hot Reload)
npm run tauri build    # Installer unter src-tauri/target/release/bundle/nsis
```

Voraussetzungen: Rust (rustup), Node 20+, Visual Studio Build Tools (MSVC), WebView2.

Entwickler-Selbsttest (Dekodier-Zeiten, Metadaten):

```bash
src-tauri/target/release/image-studio.exe --selftest pfad/zu/bild.RAF
```

## Aufbau

| Bereich | Datei |
|---|---|
| Library (SQLite, Importe, Protokoll, Vorgaben) | `src-tauri/src/catalog.rs` |
| Import, Thumbnail-Worker | `src-tauri/src/import.rs` |
| Eingebettete RAW-Vorschauen, EXIF, Fuji-Filmsimulation | `src-tauri/src/preview.rs` |
| RAW-Dekodierung (rawler, X-Trans Markesteijn) | `src-tauri/src/develop.rs` |
| Export (JPEG/PNG/TIFF + EXIF) | `src-tauri/src/export.rs` |
| GPU-Pipeline (alle Regler, Masken, Zuschnitt) | `src/lib/gl/shaders.ts`, `src/lib/gl/renderer.ts` |
| Bearbeitungsmodell | `src/lib/edits.ts` |
| MCP-Server für Claude | `mcp/server.mjs`, `src/lib/mcp.ts`, `src-tauri/src/mcp.rs` |
| Bibliothek-UI | `src/lib/library/` |
| Entwickeln-UI | `src/lib/develop/` |

Eine Library ist ein Ordner mit `library.db` und `previews/`. Neue Libraries über das Library-Menü oben links.
Bearbeitungen sind nicht-destruktiv: aktueller Stand pro Foto plus vollständiges Protokoll in der Datenbank.

## Tastenkürzel

| Taste | Funktion |
|---|---|
| ← → (↑ ↓ im Raster) | Navigieren |
| P / X / U | Pick / Ablehnen / Markierung entfernen (Shift = danach weiter) |
| 0–5, 6–9 | Sterne, Farbmarkierung |
| G / E / D | Raster / Lupe / Entwickeln |
| Strg+C / Strg+V | Einstellungen kopieren / einfügen (auch auf Auswahl) |
| Strg+Z / Strg+Y | Rückgängig / Wiederholen |
| R, M, Shift+M, K | Freistellen, Linearer Verlauf, Radialverlauf, Pinsel |
| Shift+V (oder \) | Vorher/Nachher |
| Z oder Klick | 100 % / Einpassen |
| Q | Entfernen & Generatives Füllen (Pinsel) |
| Strg + / Strg − / Strg 0, Strg+Mausrad | UI-Zoom |
| Rechtsklick auf Miniatur | Kontextmenü (Kopieren/Einfügen, Export, Markierung …) |
| O | Maskenüberlagerung |
| [ ] / Mausrad | Pinselgröße |
| Alt (beim Malen) | Pinsel radiert |
| Tab / F | Seitenleisten / Filmstreifen ein-/ausblenden |
| Strg+Shift+I / E | Import / Export |

## Mit Claude bearbeiten (MCP)

`mcp/server.mjs` ist ein MCP-Server, über den Claude die Regler von ImageStudio bedient, z. B.
„Bearbeite mal die Bilder DSCF1814 bis DSCF1897“ oder „Mach die ausgewählten Fotos etwas wärmer“.
Gerechnet wird ausschließlich in der App (dieselbe GPU-Pipeline, nicht-destruktiv, mit Protokoll und
Rückgängig). KI-Funktionen sind über MCP absichtlich nicht erreichbar. Läuft die App nicht, wird sie gestartet.

Claude Code: in diesem Ordner ist der Server über `.mcp.json` schon eingerichtet. Für Claude Desktop in
`claude_desktop_config.json` unter `mcpServers` ergänzen:

```json
"imagestudio": { "command": "node", "args": ["F:/Claude/ImageStudio/mcp/server.mjs"] }
```

Ablauf: Claude → `mcp/server.mjs` (stdio) → `src-tauri/src/mcp.rs` (nur 127.0.0.1, zufälliger Port und Token in
`%APPDATA%\ImageStudio\mcp.json`) → `src/lib/mcp.ts` (Werkzeuge). Gestartet wird
`src-tauri/target/release/image-studio.exe`; ein anderer Pfad geht über die Umgebungsvariable `IMAGESTUDIO_EXE`.
`IMAGESTUDIO_CONFIG_DIR` trennt Einstellungen und Library für Tests.

## Lokale KI

Alle Modelle laufen lokal über ONNX Runtime (DirectML auf der GPU, CPU als Fallback) und liegen unter
`%LOCALAPPDATA%\ImageStudio\models`. Fehlende Modelle lädt die App über **KI-Werkzeuge → Modelle**.

| Funktion | Modell | Lizenz | Gerät |
|---|---|---|---|
| Rauschentfernung | DRUNet (KAIR) | MIT | GPU |
| Motiv auswählen | BiRefNet lite | MIT | GPU |
| Himmel / Objekte auswählen | SegFormer-B3 ADE20K | NVIDIA, nicht-kommerziell | CPU |
| Entfernen | Big-LaMa (Carve-Export) | Apache-2.0 | CPU |
| Generatives Füllen | Stable Diffusion 1.5 Inpainting fp16 | CreativeML OpenRAIL-M | GPU |

Alle KI-Ergebnisse sind nicht-destruktiv: Masken (PNG), Rauschentfernung und Retusche-Patches liegen pro Foto
unter `<Library>/ai/<Foto-ID>/` und werden über das Protokoll rückgängig gemacht.

Masken bestehen wie in Lightroom aus Komponenten (Verlauf, Radial, Pinsel, KI-Auswahl), die addiert,
subtrahiert oder geschnitten werden.

Entwickler-Tests ohne UI:

```bash
src-tauri/target/release/image-studio.exe --models
src-tauri/target/release/image-studio.exe --aitest pfad/zu/bild.RAF mlsd
```
