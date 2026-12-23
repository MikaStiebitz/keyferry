---
name: keyferry
description: Use whenever a task needs an API key, access token, password or other secret, for example to call an authenticated API, run gh, deploy, or fill a missing GH_TOKEN, STRIPE_API_KEY or DATABASE_URL. Creates GitHub tokens and runs commands with stored secrets without revealing their values. Use it instead of asking the user to paste a key, reading .env files or printing credentials.
---

# Keyferry

Keyferry keeps the user's secrets in a local vault. You work with names such as `github-docs-1`. You never receive a value, and you do not need one.

## Workflow

1. **Look first.** Call `list_secrets`. Reuse a secret that fits the service, the rights you need and the project you work in: `project` groups secrets, and a secret of another project is not yours to use unless the user says so. Several keys of one service differ in `environment` (`development`, `test`, `staging`, `production`): take the one the task names, otherwise the least critical, and never pick `production` on your own.
2. **Nothing fits, and it is GitHub:** call `request_github_token` with the narrowest permissions and a short lifetime, and set `project`. If the work has a known end date, pass it as `expires_on` (`YYYY-MM-DD`), otherwise use `expires_in_days`. Tell the user that a Chrome window opened and that they need to choose the repositories and click "Generate token". Then call `list_secrets` with `wait_for_request`; repeat while the status is `pending`.
3. **Nothing fits, and it is another service:** ask the user to add it in the Keyferry app (⌘N) and to tell you the name. Say which rights the key needs. Do not ask for the value in chat.
4. **Use it.** Call `run_with_secrets` and map the environment variable the program reads to the secret's name.

```json
{ "argv": ["gh", "repo", "list", "--limit", "20"], "env": { "GH_TOKEN": "github-docs-1" }, "cwd": "/path/to/project" }
```

## Commands

- There is no shell. For pipes or variables use `["/bin/sh", "-c", "..."]` and refer to the secret as `"$NAME"`.
- The user confirms every new combination of command, folder and secret with Touch ID. Later runs of exactly the same command pass without a prompt, so keep command lines stable: put changing input data in files, not in arguments. If you edit a script that an approved command runs, tell the user what changed before you run it again: the approval covers the command line, not the script's content.
- Say in one sentence what a command does before you start it. The user sees the full command in the prompt.
- To set a secret at another place, pipe it into the tool that stores it: `["/bin/sh", "-c", "printf %s \"$STRIPE_API_KEY\" | gh secret set STRIPE_API_KEY --repo owner/name"]`. `vercel env add NAME production` and `wrangler secret put NAME` read the value the same way. Do this only when the user asked for it, and never pass the value as an argument.
- To limit how long a stored secret can be used, call `set_expiry` with an exact date. The user confirms it with Touch ID. The date at the provider stays as it is.
- For a dev server or test run that reads its configuration from the environment, start the program itself through `run_with_secrets`. Commands end after at most 600 seconds.

| Program | Variable |
|---|---|
| `gh`, GitHub API | `GH_TOKEN` |
| `stripe` | `STRIPE_API_KEY` |
| `wrangler` | `CLOUDFLARE_API_TOKEN`; with several accounts also set `account_id` in the Wrangler config |
| `vercel` | `VERCEL_TOKEN` |
| `npm publish` | `NPM_TOKEN`, with the literal line `//registry.npmjs.org/:_authToken=${NPM_TOKEN}` in the project's `.npmrc` |
| `supabase` | `SUPABASE_ACCESS_TOKEN` |

## Rules

- Never print, encode, split, log or write a secret to a file (piping it into a tool that stores it, as shown above, is fine), and never build a command whose purpose is to reveal one. Output is redacted, but do not rely on it.
- Do not read `.env` files, shell history, the keychain or the clipboard to find a value.
- If the user pastes a key into the chat, do not repeat or use it. Suggest replacing it, because it is now in the transcript.
- If an approval is denied, stop and ask. Do not try a variant of the command.
- `[keyferry:NAME]` in output marks a redacted value. That is expected, not an error.
- If the daemon is not reachable, ask the user to run `keyferry doctor`.
