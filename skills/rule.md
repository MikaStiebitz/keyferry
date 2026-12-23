## API keys and other secrets: use Keyferry

- When a task needs an API key, token, password or other secret, use the Keyferry MCP tools and follow the `keyferry` skill. Start with `list_secrets`.
- Never ask the user to paste a value into the chat. Never read `.env` files, shell history, the keychain or the clipboard to find one.
- Run commands that need a secret with `run_with_secrets`, using the secret's name.
- If no secret fits, request one: `request_github_token` for GitHub, `request_secret` for every other service. Both open the page with the form filled in, and the user only checks it and creates the key. Do not send the user off to set it up by hand.
- If Keyferry is not reachable, say so and ask the user to run `keyferry doctor`. Do not fall back to handling the value yourself.
