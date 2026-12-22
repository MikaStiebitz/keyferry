<div align="center">

<img src="assets/icon.png" width="112" alt="">

# Keyferry

**Dein Agent benutzt deine Keys, ohne sie je zu sehen.**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/vault-dark.png">
  <img src="assets/vault-light.png" width="760" alt="Die Tresor-App: links die Liste der Secrets, rechts ein GitHub-Token mit Kopieren-Knopf, freigegebenen Befehlen und den letzten Aufrufen">
</picture>

</div>

Keyferry ist ein Tresor für deinen Mac. Claude Code und Codex arbeiten mit Namen wie `github-docs-1`. Den echten Wert bekommt nur der Befehl, den du freigibst.

<img src="assets/flow.svg" width="100%" alt="Der Agent schickt nur einen Namen. Keyferry fragt dich per Touch ID, startet den Befehl mit dem echten Wert und gibt die geschwärzte Ausgabe zurück.">

## Installieren

Du brauchst macOS 15, Google Chrome, Xcode und Rust (`brew install rust`).

```bash
scripts/install.sh --claude --codex
```

Das Skript baut und signiert alles, startet den Hintergrunddienst, legt die App in `~/Applications` und meldet Keyferry bei deinen Agenten an: als MCP-Server und als Skill. Benutzt du nur einen der beiden, lass die andere Option weg. Danach eine neue Agenten-Sitzung starten.

Ob alles läuft, zeigt `keyferry doctor`. Fehlt der Befehl im Terminal, liegt er hier: `~/Library/Application Support/Keyferry/bin/keyferry`.

## So benutzt du es

**Deinem Agenten sagst du einfach, was du willst.** Der Skill bringt ihm bei, Keyferry von selbst zu nehmen, sobald ein Key gebraucht wird.

> Liste meine offenen Pull Requests auf. Hol dir dafür über Keyferry einen GitHub-Token mit Leserechten.

1. Chrome öffnet sich mit dem ausgefüllten GitHub-Formular. Du wählst die Repositories und klickst auf „Generate token“.
2. Keyferry nimmt den Token von der Seite, verdeckt ihn sofort und legt ihn in den Tresor.
3. Der Agent will `gh pr list` starten. Touch ID zeigt dir den ganzen Befehl.
4. Ab jetzt läuft genau dieser Befehl in diesem Ordner ohne Nachfrage.

**Keys anderer Dienste legst du selbst an.** In der App mit <kbd>⌘</kbd><kbd>N</kbd>, Wert einfügen, fertig. Anbieter und Namensvorschlag erkennt Keyferry am Key.

> Deploy das mit `cloudflare-1` aus Keyferry.

**Brauchst du selbst einen Key,** kopierst du ihn über das Schlüsselsymbol in der Menüleiste. Nach 30 Sekunden ist die Zwischenablage wieder leer.

### Für ein Projekt festlegen

Soll ein Projekt immer Keyferry benutzen, reicht ein Satz in `CLAUDE.md` oder `AGENTS.md`:

```markdown
Secrets kommen aus Keyferry (Skill `keyferry`). Keine Keys im Chat, keine `.env` lesen.
```

## Was geschützt ist und was nicht

| Geschützt | Nicht geschützt |
|---|---|
| Keys im Chatverlauf, in MCP-Antworten und Protokollen | Ein bösartiger Befehl, den du freigibst. Er bekommt den Wert und kann ihn verschicken. |
| Ausgaben von Befehlen: Keys werden geschwärzt, auch als Base64, Hex oder URL-kodiert | Werte, die ein Befehl verschlüsselt, zerlegt oder in eine Datei schreibt |
| Der Tresor auf der Platte: verschlüsselt, Schlüssel im macOS-Schlüsselbund | Schadsoftware, die unter deinem Benutzer läuft |
| Fremde Programme, die den Dienst ansprechen: nur gleich signierte dürfen | Skripte, die sich nach der Freigabe ändern. Geprüft wird nur das gestartete Programm. |
| | Kopierte Werte, solange sie in der Zwischenablage liegen (höchstens 30 Sekunden) |

Lies den Befehl in der Touch-ID-Abfrage. Sie ist die Stelle, an der du entscheidest.

## Befehle

| Befehl | Zweck |
|---|---|
| `keyferry list` | Namen und Ablaufdaten zeigen |
| `pbpaste \| keyferry add NAME` | Secret aus der Zwischenablage anlegen |
| `keyferry copy NAME` | Wert für 30 Sekunden kopieren |
| `keyferry remove NAME` | Secret löschen |
| `keyferry approvals list` | Freigegebene Befehle zeigen, mit `clear` alle entziehen |
| `keyferry doctor` | Installation prüfen |
| `keyferry uninstall` | Entfernen, der Tresor bleibt. Mit `--delete-data` wird auch er gelöscht. |

## Entwickeln

```bash
cargo test --features testing
```

```bash
node --test 'tests/extension/*.test.mjs'
```

```bash
cargo build --features testing && node scripts/e2e.mjs
```

Der letzte Test fährt den ganzen Weg ab: echtes Chrome ohne Fenster, nachgebaute GitHub-Seite, Token übernehmen, Befehl ausführen, danach alle Dateien und Ausgaben nach dem Klartext absuchen.

| Ordner | Inhalt |
|---|---|
| `src/` | Dienst, MCP-Server und Befehlszeile (Rust) |
| `app/` | Tresor-App (SwiftUI) |
| `extension/` | Chrome-Erweiterung, die den Token übernimmt |
| `skills/keyferry/` | Anleitung für Agenten |
| `docs/design.md` | Aufbau und Sicherheitsregeln |
