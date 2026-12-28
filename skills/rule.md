## API keys and other secrets: use Keyferry

- When a task needs an API key, token, password or other secret, use the Keyferry MCP tools and follow the `keyferry` skill. Start with `list_secrets`.
- Never ask the user to paste a value into the chat. Never read `.env` files, shell history, the keychain or the clipboard to find one.
- Run commands that need a secret with `run_with_secrets`, using the secret's name. If a program reads its keys from a `.env` file, `write_env_file` puts them there. Never open that file.
- Keys in the project `Shared` are for every project.
- If no secret fits, request one: `request_github_token` for GitHub, `request_secret` for every other service. Both open the page and take the finished key. While a request is open, answer what `next_step` and `page` ask for yourself. Do not send the user off to set it up by hand.
- Is the value in a `.env` file? `import_env_file` moves it into the vault without anybody reading it. Any random value will do? `generate_secret`. A command prints a new key? `run_with_secrets` with `store_output`. It is in a file? `store_secret_file`. Never ask the user to copy a file or a value into a password manager or into Keyferry.
- If Keyferry is not reachable, run `keyferry doctor` yourself and fix what it names. Ask the user only for what needs them, such as their Mac password. Do not fall back to handling the value yourself.
