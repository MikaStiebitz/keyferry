<div align="center">

<img src="assets/icon.png" width="128" alt="">

# Keyferry

**Dein Agent benutzt deine Keys, ohne sie je zu sehen.**

Ein Tresor für den Mac. Claude Code und Codex arbeiten mit Namen wie `stripe-live-shop`, den echten Wert bekommt nur der Befehl, den du freigibst.

<img src="assets/demo.gif" width="800" alt="Ein Stripe-Key wird eingefügt. Keyferry erkennt Anbieter und Umgebung und schlägt einen Namen vor. Der Key landet im Projekt Shop unter Stripe und wird für 30 Sekunden kopiert.">

</div>

## So funktioniert es

<img src="assets/flow.svg" width="100%" alt="Der Agent schickt nur einen Namen. Keyferry fragt dich per Touch ID, startet den Befehl mit dem echten Wert und gibt die geschwärzte Ausgabe zurück.">

Taucht ein Key in der Ausgabe auf, steht dort `[keyferry:stripe-live-shop]`. Im Chat landet er nie.

## Installieren

Du brauchst einen Mac mit Apple-Chip, macOS 26 und Google Chrome.

```bash
curl -fsSL https://github.com/OWNER/keyferry/releases/latest/download/install.sh | bash
```

Danach eine neue Agenten-Sitzung starten. Fertig. Das Skript legt die App in `~/Applications`, startet den Hintergrunddienst und richtet Claude Code und Codex ein, je nachdem, was es findet. Ob alles läuft, zeigt `keyferry doctor`.

**Oder dein Agent macht es.** Schick ihm diesen Satz:

> Installiere Keyferry nach der Anleitung in https://github.com/OWNER/keyferry und prüfe es mit `keyferry doctor`.

<details>
<summary>Hinweise für Agenten</summary>

1. Den Installationsbefehl oben ausführen. Er stellt keine Fragen und braucht kein `sudo`.
2. Prüfen: `"$HOME/Library/Application Support/Keyferry/bin/keyferry" doctor`. Jede Zeile muss mit ✓ beginnen, sonst steht darunter, was zu tun ist.
3. Dem Menschen sagen, dass Keyferry ab der nächsten Sitzung bereitsteht. Skill und MCP-Server sind dann geladen.

Nur einen Agenten einrichten: `| bash -s -- --claude` oder `--codex`. Keinen: `--no-agents`.

</details>

<details>
<summary>Selbst bauen</summary>

Dafür brauchst du Xcode 26 und Rust (`brew install rust`).

```bash
scripts/install.sh
```

Mit einem Apple-Zertifikat signiert das Skript damit. Ohne Zertifikat, wie beim fertigen Paket, fragt der Schlüsselbund nach jedem Update einmal nach deinem Passwort.

</details>

## Benutzen

**Sag deinem Agenten einfach, was du willst.** Ein Skill bringt ihm bei, Keyferry zu nehmen, sobald ein Key gebraucht wird.

> Liste meine offenen Pull Requests auf. Hol dir dafür über Keyferry einen GitHub-Token mit Leserechten.

1. Chrome öffnet sich mit dem ausgefüllten GitHub-Formular. Du wählst die Repositories und klickst auf „Generate token“.
2. Keyferry nimmt den Token von der Seite, verdeckt ihn sofort und legt ihn in den Tresor.
3. Der Agent will `gh pr list` starten. Touch ID zeigt dir den ganzen Befehl.
4. Ab jetzt läuft genau dieser Befehl in diesem Ordner ohne Nachfrage.

**Keys anderer Dienste legst du selbst an.** <kbd>⌘</kbd><kbd>N</kbd>, einfügen, speichern. Rund 45 Arten von Keys erkennt Keyferry an ihrer Form, weitere Anbieter am Namen, und schlägt dir einen Namen vor.

> Deploy das mit `cloudflare-shop` aus Keyferry.

**Brauchst du selbst einen Key,** kopierst du ihn über das Schlüsselsymbol in der Menüleiste. Nach 30 Sekunden ist die Zwischenablage wieder leer.

### Sortiert nach Projekt, Anbieter und Umgebung

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/vault-dark.png">
  <img src="assets/vault-light.png" width="100%" alt="Die Tresor-App: links die Secrets nach Projekten sortiert, der Eintrag Stripe ist aufgeklappt und zeigt Test, Staging und Produktion, rechts ein GitHub-Token mit Kopieren-Knopf, freigegebenen Befehlen und den letzten Aufrufen">
</picture>

Hat ein Projekt mehrere Keys eines Anbieters, stehen sie unter einem Eintrag, den du aufklappst: Entwicklung, Test, Staging, Produktion. Bei Stripe liest Keyferry die Umgebung schon am Key ab.

Dein Agent sieht beides. Für den Shop nimmt er den Stripe-Key vom Shop, und den Produktions-Key nur, wenn du ihn nennst. Welche Umgebung ein Befehl benutzt, steht auch in der Touch-ID-Abfrage.

### Aussehen und App-Sperre

Mit <kbd>⌘</kbd><kbd>,</kbd> stellst du hell oder dunkel ein, dazu Farbe und Durchsicht des Glases. Dort schaltest du auch die App-Sperre ein: Der Tresor öffnet sich dann nur mit Touch ID oder dem Passwort deines Macs und schließt sich nach ein paar Minuten von selbst.

### Fest im Projekt verankern

Soll ein Projekt immer Keyferry benutzen, reicht ein Satz in `CLAUDE.md` oder `AGENTS.md`:

```markdown
Secrets kommen aus Keyferry (Skill `keyferry`, Projekt „Shop“). Keine Keys im Chat, keine `.env` lesen.
```

### Mit deinem Passwortmanager

| | So geht es |
|---|---|
| **1Password** | Füge statt des Keys einen Verweis ein: `op://Tresor/Eintrag/Feld`. Der Wert bleibt in 1Password, Keyferry holt ihn erst, wenn ein Befehl ihn braucht. Voraussetzung ist die [1Password-CLI](https://developer.1password.com/docs/cli/get-started/) mit eingeschalteter App-Integration. |
| **Apple Passwörter und andere** | Rechtsklick ins Feld „Wert“, dann „Automatisch ausfüllen“ und „Passwörter“. Das übernimmt den Key einmalig in den Tresor. Dauerhaft verknüpfen lässt Apple andere Apps nicht. |

## Sicherheit

Nichts liegt im Klartext auf der Platte.

| Was | Wie es liegt |
|---|---|
| Keys, Namen, Projekte, Notizen, Freigaben | Eine Datei, verschlüsselt mit XChaCha20-Poly1305 |
| Protokoll der Aufrufe | Jede Zeile einzeln verschlüsselt, Werte stehen nie darin |
| Der Schlüssel dazu | Im macOS-Schlüsselbund, nur für Keyferry freigegeben |

Kopieren, Ersetzen und Löschen brauchen jedes Mal Touch ID. Eine Funktion, die einen Wert anzeigt oder an ein Programm zurückgibt, gibt es nicht, auch nicht für die App.

| Davor schützt Keyferry | Davor nicht |
|---|---|
| Keys im Chatverlauf, in MCP-Antworten und Protokollen | Ein bösartiger Befehl, den du freigibst. Er bekommt den Wert und kann ihn verschicken. |
| Keys in der Ausgabe von Befehlen, auch als Base64, Hex oder URL-kodiert | Werte, die ein Befehl verschlüsselt, zerlegt oder in eine Datei schreibt |
| Fremde Programme, die den Dienst ansprechen: nur gleich signierte dürfen | Schadsoftware, die unter deinem Benutzer läuft |
| | Skripte, die sich nach der Freigabe ändern. Geprüft wird nur das gestartete Programm. |
| | Kopierte Werte, solange sie in der Zwischenablage liegen (höchstens 30 Sekunden) |

**Lies den Befehl in der Touch-ID-Abfrage.** Sie ist die Stelle, an der du entscheidest. Alle Regeln und bekannten Grenzen stehen in [docs/design.md](docs/design.md).

## Befehle

| Befehl | Zweck |
|---|---|
| `keyferry list` | Namen und Ablaufdaten zeigen |
| `pbpaste \| keyferry add NAME` | Secret aus der Zwischenablage anlegen, mit `--project SHOP` gleich im richtigen Projekt |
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

**Neues Icon:** `assets/Keyferry.icon` im Icon Composer bearbeiten, dann

```bash
xcrun actool assets/Keyferry.icon --compile app/Resources --app-icon Keyferry --platform macosx --minimum-deployment-target 26.0 --output-partial-info-plist /dev/null
```

**Veröffentlichen:** Ein Tag wie `v0.1.0` baut das Paket über GitHub Actions und hängt es an das Release. Von Hand geht es mit `scripts/package.sh ADRESSE`.

## Lizenz

[MIT](LICENSE). Die Logos stammen aus [Simple Icons](https://simpleicons.org) (CC0). Marken gehören ihren Inhabern, Keyferry steht mit ihnen in keiner Verbindung.
