## API keys and other secrets: use Keyferry

- When a task needs an API key, token, password or other secret, use the Keyferry MCP tools and follow the `keyferry` skill. Start with `list_secrets`.
- Never ask the user to paste a value into the chat. Never read `.env` files, shell history, the keychain or the clipboard to find one.
- Run commands that need a secret with `run_with_secrets`, using the secret's name.
- If no secret fits, request one: `request_github_token` for GitHub, `request_secret` for every other service. Both open the page with the form filled in, and the user only checks it and creates the key. Do not send the user off to set it up by hand.
- If you create a key yourself (signing key, keystore, webhook secret), write it straight to a file without showing it and store it with `store_secret_file`. Never ask the user to copy a file or a value into a password manager or into Keyferry.
- If Keyferry is not reachable, run `keyferry doctor` yourself and fix what it names. Ask the user only for what needs them, such as their Mac password. Do not fall back to handling the value yourself.
