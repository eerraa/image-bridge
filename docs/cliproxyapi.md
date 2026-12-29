# GPT Image 2.6 through CLIProxyAPI

CLIProxyAPI can hold ChatGPT sign-ins and OpenAI API keys side by side. For images they are not the
same. Both were tried with version 8.1.38 on 29 December 2026, asking for `gpt-image-2.6-sunburst`:

| | ChatGPT sign-in | OpenAI API key |
| --- | --- | --- |
| Model in the answer | `gpt-image-2-codex` | `gpt-image-2.6-sunburst` |
| `--size`, `--quality` | Ignored | Used |
| Cost | Usage of the subscription | OpenAI's API prices |

To pay for images only, give the key a model name of its own. In CLIProxyAPI's `config.yaml`:

```yaml
api-keys:
  codex:
    - name: openai-images
      base-url: "https://api.openai.com/v1"
      keys:
        - api-key: "..."
          models:
            - name: "gpt-image-2.6-sunburst"
              alias: "openai-api/gpt-image-2.6-sunburst"
```

The key then answers only to that alias. Chats and requests for the plain model name keep using the
sign-ins. Do not use `prefix` for this: it also offers the key under the plain name, unless
`force-model-prefix` is on.

Then tell image-bridge to ask for that name:

```text
image-bridge provider set gpt --codex --model openai-api/gpt-image-2.6-sunburst
image-bridge doctor --connect
```

## Several keys, and keys that come and go

Repeat the entry for each key. CLIProxyAPI then takes turns between the keys, unless you set another
order there, and moves on when one has no credit left. image-bridge sends each request once to the proxy
and does not know how many keys there are, so it needs no change when you add or remove one.

- **Every key needs the `models` list.** A key without the list offers all GPT models, and CLIProxyAPI
  then also uses it for your chats, at API prices. The same happens if you empty the list later.
- **No key left?** The proxy answers `model_not_found`. An enabled fallback then makes the image, and
  `image-bridge doctor --connect` says that the model is not listed any more.
- **One key without credit** goes unnoticed as long as another one works. Look at the usage page of OpenAI
  now and then.

## From another computer

image-bridge on another computer can use the same CLIProxyAPI, with one of the client keys from its
`access` settings. The address must start with `https://`; plain `http` works only on the computer where the
proxy runs. A proxy that listens on `127.0.0.1` can stay that way if something in front of it provides HTTPS,
such as [Tailscale Serve](https://tailscale.com/kb/1312/serve), Tailscale Funnel or another reverse proxy.
Tried on 29 December 2026 with version 8.1.38, from the computer of the proxy itself: an image through
Serve, and only `doctor --connect` through Funnel.

If Codex on the other computer already uses that address:

```text
image-bridge setup --gpt codex --model openai-api/gpt-image-2.6-sunburst
```

Otherwise:

```text
image-bridge setup --gpt https://<name>.<tailnet>.ts.net/v1 --model openai-api/gpt-image-2.6-sunburst
image-bridge key set
```

Add the port to the address if it is another one than 443. `key set` asks for the client key of
CLIProxyAPI, not for an OpenAI key. Check with `image-bridge doctor --connect`.

- Whoever has a client key can make images at the cost of your OpenAI keys. Give each computer its own.
- Serve is reachable only in your tailnet and is enough for computers in it. Funnel is for computers outside
  it. It opens the address to the whole internet, where only the client key protects your proxy, so use a
  long random one and open nothing but `/v1`.
- The Antigravity fallback uses only accounts that are signed in on the other computer.

## Good to know

`--codex` is for a Codex that already uses CLIProxyAPI; otherwise give its address with `--base-url`.
When CLIProxyAPI finds no key that works, the next enabled provider gets the request. With
`max-retry-credentials: 0`, it tries every available key first; a higher number is the most it tries.
