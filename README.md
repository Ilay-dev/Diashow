# Diashow

Eine minimalistische, schnelle Diashow-App in **Rust** mit dunklem Schwarz-Weiß/Graustufen-Design (ohne Akzentfarben).

## Funktionen

- **Steuerungseinheit (Dashboard) & separates Diashow-Pop-up-Fenster**
- **Vollbild per `F`** (oder Doppelklick) direkt im Diashow-Fenster (`Esc` zum Beenden)
- **Ordner-Verwaltung**: Mehrere Ordner hinzufügen/entfernen, optional inkl. Unterordner
- **Apple Live Photos**: Automatische Erkennung und Wiedergabe von gepaarten `.HEIC`/`.JPG` + `.MOV` Dateien (via `ffmpeg`, fällt ohne `ffmpeg` sauber auf das Standbild zurück)
- **Geschwindigkeit & Übergänge**: Frei einstellbare Anzeigedauer (1–60 s) + Schnell-Presets sowie 6 flüssige Übergänge (*Kein*, *Überblenden*, *Schwarzblende*, *Schieben ←/→*, *Sanfter Zoom*) mit einstellbarer Übergangsdauer
- **Plattformübergreifend**: Läuft nativ auf Windows, macOS und Linux

## Tastenkürzel im Diashow-Fenster

| Taste | Funktion |
| --- | --- |
| `F` / Doppelklick | Vollbild ein / aus |
| `Esc` | Vollbild beenden |
| `Leertaste` | Pause / Weiter |
| `←` / `→` | Vorheriges / Nächstes Foto |

## Selbst kompilieren

```bash
cargo build --release
```

Die fertige Binary liegt anschließend unter `target/release/diashow.exe` (Windows) bzw. `target/release/diashow` (macOS/Linux).

> **Hinweis zu Apple Live Photos & HEIC:** Für die Wiedergabe von `.MOV`-Live-Photos und `.HEIC`-Dateien muss `ffmpeg` im `PATH` oder direkt neben der ausführbaren Datei liegen. Standardformate (`JPG`, `PNG`, `WebP`, `GIF`, `BMP`, `TIFF`) funktionieren vollständig ohne externe Abhängigkeiten.
