# Results in detail

## Fields

| Field | Meaning |
| --- | --- |
| `files` | Absolute paths of the saved images; with `dry_run`, of the images that would be saved |
| `provider`, `model` | What produced the image |
| `request_id` | The server's id, useful for its support or usage page. In errors it is part of `message` |
| `attempts` | Providers that were tried and did not deliver: `message` says why, `action` what helps, `retry_after_secs` how long the server asked to wait |
| `guidance` | Only with `unavailable`, `refused`, `uncertain` and an `invalid_request` from the server: `billed` (`no`, `maybe`, `unknown`), `retry`, `user_actions` and `unused_providers`, the enabled providers that did not get the request |
| `warnings` | For example another model or size than requested, an adjusted file extension or fewer images than requested |
| `pending_id` | The record that blocks an identical request. `duplicate_blocked` has this and no `guidance` |

The extension follows the real file type. If a server returns JPEG for `a.png`, the file is saved
as `a.jpg` and `warnings` says so. Always use the paths in `files`.

## `uncertain` and `duplicate_blocked`

The request was sent, but there is no clear answer: a timeout, a dropped connection, a server
error, or the program was stopped. The image may have been generated and billed.

1. Do not repeat it and do not switch to another tool on your own.
2. If the message says that a response or image files were kept, look there. An image file may be
   incomplete; if it is good, save it with `image-bridge import`. A kept response can contain a
   link to the image. Give it to the user instead of opening it yourself.
3. Tell the user what happened, including the request id if there is one. They can check the
   usage page of the server.
4. If the user accepts a possible second charge, run the same command with `--allow-duplicate`.
5. If the user wants to drop it, run `image-bridge pending clear <pending_id>`.

`image-bridge pending list` shows open records. They contain no prompt.

## `file` after generation

If the image was generated but could not be saved, the message names the folder where it was
kept. Save it with:

```text
image-bridge import --from <kept file> --out <new path>
```

## `unavailable`

| `code` | Usual reason |
| --- | --- |
| `no_api_key` | The user has to run `image-bridge key set`, or, if Codex has a server of its own, `provider set gpt --codex` |
| `no_codex_connection` | Codex's settings name no usable server. The message says why |
| `connection_failed` | Server not running, wrong address, no network, untrusted certificate |
| `unauthorized` | Key not valid for this server |
| `not_found` | Wrong base URL, image endpoint turned off, or model no longer offered. Behind a proxy, usually the last API key for that model was removed or turned off |
| `rate_or_quota_limited` | Wait, or check the quota or credit. Behind a proxy, the message may be about only one of several keys or accounts, so do not conclude that all are used up |
| `no_account_available` | The proxy has no account it could use: signed out, turned off or at a limit |
| `turned_off` | The user turned off, changed or removed this provider while the request was running |
| `adapter_not_found`, `adapter_not_started`, `adapter_unavailable` | Local program missing, or it reported a problem |

`image-bridge doctor --connect` asks the server for its model list. This sends the key to that
server but generates nothing.
