# Keyferry: Design des ersten Schnitts (GitHub)

## Ziel

Eine KI kann GitHub-Tokens anfordern, unter einem Namen ablegen und für Befehle benutzen, ohne dass der Wert in Transkript, MCP-Antworten, Logs oder im Klartext auf der Platte landet.

**Schutzumfang:** versehentliches Leaken. Die KI darf beliebige Befehle mit einem Secret vorschlagen, der Mensch gibt jeden neuen Befehl per Touch ID frei. Ein freigegebener bösartiger Befehl kann den Wert verschicken; davor schützt dieser Schnitt nicht.

**Nicht dabei:** andere Dienste, Rezept-Format, Rotation, Team-Funktionen, `.env`-Export.

## Ansätze

| Ansatz | Bewertung |
|---|---|
| Beliebige Befehle mit Freigabe (gewählt) | Passt sofort zu jedem CLI. Schützt nicht vor einem freigegebenen bösartigen Befehl. |
| Nur feste Ziele, etwa `api.github.com` | Hält auch gegen eine manipulierte KI, braucht aber je Dienst eigene Arbeit. |
| `.env`-Datei als Ziel | Verworfen: Die KI kann die Datei lesen. |
| KI steuert die GitHub-Seite | Verworfen: Das Formular ist per URL vorausfüllbar, die Anmeldung braucht ohnehin den Menschen. |

Statt vier getrennter Programme gibt es ein signiertes Programm mit mehreren Modi. Das macht die Prüfung der Gegenstelle einfach.

## Bausteine

Ein signiertes Rust-Programm `keyferry`:

| Modus | Aufgabe |
|---|---|
| `daemon` | LaunchAgent. Tresor, Freigaben, Chrome-Start, Befehlsausführung. Unix-Socket. |
| `mcp` | MCP-Server über stdio. Reicht Anfragen an den Daemon weiter. |
| `native-host` | Von Chrome gestartet. Reicht Nachrichten der Extension an den Daemon weiter. |
| `setup`, `uninstall`, `doctor`, `list`, `remove`, `approvals` | Für den Menschen. |

Dazu eine Chrome-Extension (Manifest V3), nur für `https://github.com/settings/*`.

## Regeln, die immer gelten

1. **Kein Nachrichtentyp des Daemons gibt je einen Secret-Wert zurück**, an niemanden. Werte fließen nur hinein (Extension) und in die Umgebung eines freigegebenen Kindprozesses.
2. Der Daemon spricht nur mit Prozessen, die die eigene Code-Signatur tragen (Audit-Token des Sockets gegen die eigene Designated Requirement).
3. Ein Token wird nur angenommen, wenn der Elternprozess des `native-host` genau das Chrome ist, das der Daemon gestartet hat, und eine offene Anfrage existiert.
4. Fehlertexte, Logs und `Debug`-Ausgaben enthalten nie Werte.
5. Im Zweifel ablehnen.

## Token anfordern

1. MCP-Tool `request_github_token` mit Name, Rechten, Ablauf (1 bis 366 Tage, Standard 30), optional Beschreibung und Besitzer.
2. Der Daemon legt eine Anfrage mit zufälliger ID an (15 Minuten gültig, nur eine gleichzeitig) und startet Chrome mit eigenem Profil und `--remote-debugging-pipe`. Über diese private Pipe lädt er die Extension und öffnet `https://github.com/settings/personal-access-tokens/new?...`.
3. Der Mensch meldet sich an, wählt Repos und klickt auf „Generate token“.
4. Das Content-Script sieht den Token per MutationObserver, verdeckt ihn sofort überall im DOM und schickt ihn über den Service Worker an `native-host` und Daemon.
5. Der Daemon speichert ihn verschlüsselt und bestätigt. Die Seite zeigt eine Erfolgsmeldung, Chrome schließt sich kurz danach.
6. Schlägt das Speichern fehl, kann der Mensch den Token auf der Seite wieder einblenden.

## Befehl ausführen

1. MCP-Tool `run_with_secrets`: `argv` als Liste, Arbeitsordner, Zuordnung Umgebungsvariable zu Secret-Name, Timeout.
2. Freigabe-Schlüssel: Hash über Secret-IDs, Variablennamen, aufgelösten Programmpfad, SHA-256 des Programms, `argv` und Arbeitsordner. Unbekannt: Touch ID mit vollständig angezeigtem Befehl. Bestätigt: dauerhaft gemerkt, bis das Secret entfernt oder die Freigaben gelöscht werden.
3. Der Daemon startet den Prozess selbst, ohne Shell, mit minimaler Umgebung und eigener Prozessgruppe.
4. Die Ausgabe wird vollständig geschwärzt, bevor sie gekürzt wird: alle gespeicherten Werte roh, als Base64 (alle drei Ausrichtungen, auch URL-sicher), Hex und Prozent-kodiert, dazu Muster für GitHub-Tokens.

## Tresor

Eine Datei, XChaCha20-Poly1305, zufällige Nonce pro Schreibvorgang, atomar ersetzt, Modus 0600. Sie enthält Secrets, Metadaten und Freigaben. Der Hauptschlüssel liegt im macOS-Schlüsselbund. Fehlt der Schlüssel, obwohl eine Tresordatei existiert, legt der Daemon keinen neuen Tresor an, sondern meldet einen Fehler.

## Bekannte Grenzen

- Prozesse desselben Nutzers können die Umgebung laufender Kindprozesse teilweise auslesen.
- Befehle können Werte in Dateien schreiben oder so umformen, dass die Schwärzung sie nicht erkennt.
- Skripte, die ein freigegebener Befehl aufruft, können sich nach der Freigabe ändern; nur das Programm selbst wird geprüft.
- Während der Token für Sekundenbruchteile auf der Seite steht, könnte ein Programm mit Bildschirmzugriff ihn sehen.
