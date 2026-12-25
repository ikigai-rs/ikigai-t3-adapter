# ikigai-t3-adapter

Shows [gonk](https://github.com/ikigai-rs/ikigai-gonk) ledgers in the Issues panel of
[T3 Code](https://github.com/pingdotgg/t3code), read-only, with no change to T3 and none to gonk.

**Status: not usable yet.** The local door, the key and the first query are built and tested
against a stand-in for gonk. The connection to gonk is the next step, so today T3 shows "This
version of ikigai-t3-adapter cannot connect to gonk yet."

## How it works

T3 Code reads issues from Linear. This program runs beside T3 on your machine and answers those
reads from gonk instead:

1. T3's server is started with `T3CODE_LINEAR_API_URL` naming this program's address on
   `127.0.0.1`.
2. T3 sends its Linear queries here, with a key this program made and you pasted into T3's Linear
   key field.
3. This program checks the request, reads gonk, and answers in Linear's shapes: a ledger is a
   team, and an item is an issue.

It supports T3 Code `v0.1.17`. `T3CODE_LINEAR_API_URL` is a setting T3 uses for its own tests and
does not promise to keep.

## If T3 says "Linear rejected the API key"

T3 says this for three different things:

- **The key in T3 is not this program's current one.** Make a new one with
  `ikigai-t3-adapter key new` and paste it into T3.
- **T3 no longer reads `T3CODE_LINEAR_API_URL`** and sent the key to Linear itself. The key opens
  nothing except this program on this machine. Replace it all the same.
- **This program took T3 for a web page and refused it.** That happens if T3's server sends an
  `Origin`, `Cookie` or `Sec-Fetch-Site` header. Node's own `fetch`, which the
  supported version uses, sends none of them.

If a new key is rejected too, it is one of the last two, and another key will not help.

## Commands

| Command | What it does |
|---|---|
| `ikigai-t3-adapter key new` | Makes a key and prints it once. Any earlier key stops working at once. |
| `ikigai-t3-adapter serve` | Answers T3 until you stop it. |

`key new` writes only the key to standard output, so `ikigai-t3-adapter key new | pbcopy` puts it
on a Mac's clipboard. A key works for 90 days.

## Settings

Flat lines in `config.toml` in the ikigai config home (`~/.config/ikigai`, or the directory given
with `--config-home`):

| Key | Default | Meaning |
|---|---|---|
| `t3-adapter.port` | `1071` | The port on `127.0.0.1`. `0` takes any free one. |
| `t3-adapter.viewer` | `"t3-adapter"` | Who "assigned to me" means in T3. |

Write each on a line of its own, without quotes or spaces in the key. An unknown `t3-adapter.` key,
or one written another way, stops the start. No setting makes the program listen on any address
but `127.0.0.1`.

## What it refuses

Any program or web page on your machine can try a local port. This one answers only a `POST` of
JSON to `/graphql`, addressed to `127.0.0.1` or `localhost`, with the key, from something that is
not a browser. It reads at most 64 KiB. It refuses a query that nests too deep, or that grows too
large once its fragments and variables are written out where they are used.

It serves 64 connections at once and tells the next client that it is full. A connection that says
nothing is closed after 10 seconds.

Every change T3 asks for is refused: ledgers are read-only here.

The key itself is not stored. `t3-adapter/key.json` in the config home, readable by you alone,
holds its SHA-256 and its expiry.

## Accessibility

[ACCESSIBILITY.md](ACCESSIBILITY.md) lists what this program says to people, how that is tested
and what is not tested yet.

## License

MIT OR Apache-2.0. The files under `crates/ikigai-t3-adapter/tests/t3/` are copied from T3 Code
under its own MIT license, which is beside them.
