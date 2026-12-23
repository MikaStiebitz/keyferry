# Keyferry: Design

## Ziel

Eine KI kann GitHub-Tokens anfordern, unter einem Namen ablegen und für Befehle benutzen, ohne dass der Wert in Transkript, MCP-Antworten, Logs oder im Klartext auf der Platte landet. Der Mensch hat denselben Tresor als Mac-App: anlegen, kopieren, ersetzen, Freigaben entziehen.

**Schutzumfang:** versehentliches Leaken. Die KI darf beliebige Befehle mit einem Secret vorschlagen, der Mensch gibt jeden neuen Befehl per Touch ID frei. Ein freigegebener bösartiger Befehl kann den Wert verschicken; davor schützt dieser Schnitt nicht.

**Nicht dabei:** automatisches Holen von Keys bei anderen Diensten als GitHub, Rotation, Team-Funktionen, `.env`-Export. Keys anderer Dienste legt der Mensch selbst an.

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
| `app-bridge` | Von der Tresor-App gestartet. JSON-Zeilen über stdio, nur erlaubte Anfragen. |
| Native Host | Von Chrome gestartet (erstes Argument `chrome-extension://…`). Reicht Nachrichten der Extension an den Daemon weiter. |
| `setup`, `uninstall`, `doctor`, `list`, `add`, `copy`, `remove`, `approvals` | Für den Menschen. |

Dazu:

- eine Chrome-Extension (Manifest V3), nur für GitHub-Einstellungen und die Anmeldeseiten davor
- eine SwiftUI-App mit Menüleisten-Menü
- ein Skill, der Agenten erklärt, wann und wie sie Keyferry benutzen

## Regeln, die immer gelten

1. **Kein Nachrichtentyp des Daemons gibt je einen Secret-Wert zurück**, an niemanden, auch nicht an die App. Werte fließen nur hinein (Extension, App, `keyferry add`), in die Umgebung eines freigegebenen Kindprozesses und nach Touch ID in die Zwischenablage.
2. Der Daemon spricht nur mit Prozessen, die die eigene Code-Signatur tragen (Audit-Token des Sockets gegen die eigene Designated Requirement).
3. Ein Token wird nur angenommen, wenn der Elternprozess des `native-host` genau das Chrome ist, das der Daemon gestartet hat, und eine offene Anfrage existiert.
4. Fehlertexte, Logs und `Debug`-Ausgaben enthalten nie Werte.
5. Im Zweifel ablehnen.

## Token anfordern

Schließt der Mensch das Fenster, gilt die Anfrage als abgebrochen.

1. MCP-Tool `request_github_token` mit Name, Rechten, Ablauf (1 bis 366 Tage, Standard 30), optional Beschreibung und Besitzer.
2. Der Daemon legt eine Anfrage mit zufälliger ID an (15 Minuten gültig, nur eine gleichzeitig) und startet Chrome mit eigenem Profil und `--remote-debugging-pipe`. Über diese private Pipe lädt er die Extension und öffnet `https://github.com/settings/personal-access-tokens/new?...`.
3. Der Mensch meldet sich an, wählt Repos und klickt auf „Generate token“.
4. Das Content-Script sieht den Token per MutationObserver, verdeckt ihn sofort überall im DOM und schickt ihn über den Service Worker an `native-host` und Daemon.
5. Der Daemon speichert ihn verschlüsselt und bestätigt. Die Seite zeigt eine Erfolgsmeldung, Chrome schließt sich kurz danach.
6. Schlägt das Speichern fehl oder antwortet der Daemon nicht, bleibt der Token verdeckt. Der Mensch kann es erneut versuchen oder ihn einblenden.

## Befehl ausführen

1. MCP-Tool `run_with_secrets`: `argv` als Liste, Arbeitsordner, Zuordnung Umgebungsvariable zu Secret-Name, Timeout.
2. Freigabe-Schlüssel: Hash über Secret-IDs, Variablennamen, aufgelösten Programmpfad, SHA-256 des Programms, `argv` und Arbeitsordner. Unbekannt: Touch ID mit vollständig angezeigtem Befehl. Bestätigt: dauerhaft gemerkt, bis das Secret entfernt oder die Freigabe entzogen wird. Eine offene Abfrage hält nur neue Befehle auf. Ist der Aufrufer weg, wird weder gefragt noch gestartet.
3. Der Daemon startet den Prozess selbst, ohne Shell, mit minimaler Umgebung und eigener Prozessgruppe.
4. Die Ausgabe wird vollständig geschwärzt, bevor sie gekürzt wird: alle gespeicherten Werte roh, als Base64 (alle drei Ausrichtungen, auch URL-sicher), Hex, URL-kodiert und JSON-maskiert (jeweils in den Schreibweisen gängiger Bibliotheken). PEM-Blöcke werden zeilenweise erkannt, Passwörter in Verbindungsadressen auch einzeln. Endet die Ausgabe mitten in einem Secret, wird der Anfang verdeckt.
5. Unbekannte Secrets werden trotzdem erkannt (`detect.rs`): rund 45 Anbietermuster, private Schlüssel und zufällige Werte, die einem sprechenden Namen wie `API_KEY` zugewiesen sind.

## Eigene Secrets

- **Anlegen** braucht keine Freigabe: Es fließt nur etwas hinein. Den Anbieter erkennt der Daemon am Wert.
- **Kopieren, Ersetzen, Entfernen** brauchen jedes Mal Touch ID. Beim Ersetzen bleiben die Freigaben gültig.
- **Zwischenablage:** Der Daemon schreibt selbst hinein, als vertraulich markiert, ohne geräteübergreifende Zwischenablage, und leert sie nach 30 Sekunden, falls sie sich nicht geändert hat.

## Projekte und Umgebungen

Ein Secret gehört zu höchstens einem Projekt und hat höchstens eine Umgebung (Entwicklung, Test, Staging, Produktion). Name, Projekt, Umgebung und Notiz sieht auch der Agent. Sie zu ändern braucht keine Freigabe: Der Wert und die Freigaben bleiben unberührt. Die Umgebung hält keinen Befehl auf, sie steht aber in der Touch-ID-Abfrage.

Die App schlägt die Umgebung nach Art und Name des Keys vor. Mehrere Keys eines Anbieters im selben Projekt stehen in der Seitenleiste unter einem Eintrag.

## App-Sperre

Freiwillig, in den Einstellungen. Sie verdeckt Namen und Verlauf vor jemandem, der am entsperrten Mac sitzt, und öffnet sich mit Touch ID oder dem Mac-Passwort. Sie greift nach einer einstellbaren Zeit ohne Fokus, beim Sperren des Bildschirms und im Ruhezustand. Ein Schutz der Werte ist sie nicht: Der Daemon fragt unabhängig davon nach Touch ID, und Programme unter demselben Benutzer können die Einstellung ändern.

## Passwortmanager

Beginnt ein Wert mit `op://`, ist er ein Verweis auf 1Password. Im Tresor liegt dann nur der Verweis, verschlüsselt wie ein Wert, und `List` nennt nur die Quelle.

- Der Daemon ruft `op read` auf, beim Anlegen einmal zur Probe und danach für jeden freigegebenen Befehl und jedes Kopieren. Er prüft vorher, dass `op` von 1Password signiert ist.
- Ob der Mensch dafür entsperren muss, entscheidet 1Password. Die Freigabe durch Keyferry kommt immer zuerst.
- Der geholte Wert lebt nur für diesen Aufruf im Speicher. Die Schwärzung kennt ihn dort auch. Werte anderer verknüpfter Secrets kennt sie nicht, nur ihre übliche Form.
- Apple bietet für die Passwörter-App keine Schnittstelle an. Dort hilft nur das einmalige Ausfüllen durch macOS.

## Tresor

Eine Datei, XChaCha20-Poly1305, zufällige Nonce pro Schreibvorgang, atomar ersetzt, Modus 0600. Sie enthält Secrets, Metadaten und Freigaben. Der Hauptschlüssel liegt im macOS-Schlüsselbund. Fehlt der Schlüssel, obwohl eine Tresordatei existiert, legt der Daemon keinen neuen Tresor an, sondern meldet einen Fehler.

Das Protokoll (`audit.log`) enthält Zeit, Ereignis, Secret-Namen, Programm und einen Hash der Argumente. Jede Zeile ist einzeln mit demselben Schlüssel verschlüsselt.

## Bekannte Grenzen

- Kopierte Werte kann bis zu 30 Sekunden lang jedes Programm desselben Nutzers aus der Zwischenablage lesen, auch ein Agent. Ein Agent kann das Kopieren auch selbst anstoßen; ohne Touch ID passiert dann nichts.
- Prozesse desselben Nutzers können die Umgebung laufender Kindprozesse teilweise auslesen.
- Befehle können Werte in Dateien schreiben oder so umformen, dass die Schwärzung sie nicht erkennt.
- Skripte, die ein freigegebener Befehl aufruft, können sich nach der Freigabe ändern; nur das Programm selbst wird geprüft.
- Während der Token für Sekundenbruchteile auf der Seite steht, könnte ein Programm mit Bildschirmzugriff ihn sehen.
