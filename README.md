# ikigai-t3-adapter

Shows [gonk](https://github.com/ikigai-rs/ikigai-gonk) ledgers in the Issues panel of
[T3 Code](https://github.com/pingdotgg/t3code), read-only, with no change to T3 and none to gonk.

**Status: it lists ledgers, not yet their items.** T3 accepts the key and is given the ledgers you
chose, as teams. Asked for the items in one, it answers "This version of ikigai-t3-adapter lists
ledgers only. It cannot show their items yet." It is not released, so you build it with cargo.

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

## Connect it

You need a running gonk, and cargo to build this program with.

1. **Install it**, from a clone of this repository:

   ```sh
   cargo install --locked --path crates/ikigai-t3-adapter
   ```

2. **Enroll it with gonk.** On the machine gonk runs on, name each ledger T3 may show, and no more:

   ```sh
   ikigai-gonk client add t3-adapter --ledger my-app=read --ledger notes=read
   ```

   This makes a folder with a certificate and its private key, `gonk/quic/clients/t3-adapter` in
   gonk's config home. Then restart gonk, because it reads its certificates when it starts.

3. **Say where that folder is.** If gonk runs on this machine with the same config home, add this
   line to `~/.config/ikigai/config.toml`:

   ```toml
   t3-adapter.cert-dir = "gonk/quic/clients/t3-adapter"
   ```

   If gonk runs elsewhere, copy the folder to `~/.config/ikigai/t3-adapter/gonk` over a channel you
   trust, keep `client.key` readable by you alone (`chmod 600`), and name gonk's address:

   ```toml
   t3-adapter.gonk = "192.0.2.7:1062"
   ```

4. **See that it works.** `check` says which gonk and which certificate it uses, and which ledgers
   T3 would show:

   ```sh
   ikigai-t3-adapter check
   ```

   A ledger with nothing filed in it is not listed by gonk, and so is not shown.

5. **Make the key and start.** Leave `serve` running:

   ```sh
   ikigai-t3-adapter key new
   ikigai-t3-adapter serve
   ```

6. **Start T3's server** with the setting `serve` printed, and paste the key into T3's Linear key
   field:

   ```sh
   T3CODE_LINEAR_API_URL=http://127.0.0.1:1071/graphql
   ```

gonk may be stopped and started at any time. While it is down, T3 shows a sentence that says so, and
the next query after it is back is answered.

## Codes

T3 writes an issue as `MYAPP-12`, and accepts only letters and digits before the number, a letter
first. So each ledger gets a code the first time it is seen: `my-app` becomes `MYAPP`.

- **A ledger whose name makes no code**, such as `2026`, is not shown until you give it one:
  `ikigai-t3-adapter code set 2026 Y2026`.
- **Two ledgers whose names make the same code**, such as `my-app` and `my_app`, stop the start until
  you give one of them another. If the second appears while the program runs, neither is shown
  unless it has a code already, one line says so, and the rest are served.
- **A code is for good.** It is never changed, and never given to another ledger, even when its own
  is gone: an old `MYAPP-12` in a chat must not come to mean something else. gonk does not say
  whether a ledger was deleted or is no longer granted, so either way the code waits for the same
  name.

The codes are in `t3-adapter/codes.toml` in the config home, and nowhere else. Keep a copy with your
other settings. The file may be a link to one you keep somewhere else, and stays a link. Several
config homes may link to one file on the same machine. A `.lock` file appears beside the file itself,
so for a link, beside its target. It is empty and need not be kept.

**If the file is lost**, bring a copy back before you start the program again. Without it every
ledger gets a new code. A code you set is gone, and another ledger may get it. T3 remembers a
project's ledger by its code, so it may then show one ledger for another.

- While `serve` runs, it notices that the file is gone or has lost a code. T3 is told so, and
  nothing is written until the file is back.
- If `serve` was started without the file, stop it before you bring the file back, and start it again
  after.
- When `serve` starts, it cannot tell a lost file from a first start. It says that there is no codes
  file, and goes on. A link to a file that is not there stops the start.

If a new code cannot be written down, its ledger is not shown, one line says why, and the others are.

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
| `ikigai-t3-adapter check` | Says which gonk, certificate, ledgers and codes `serve` would use. Changes nothing, and fails if gonk cannot be read. |
| `ikigai-t3-adapter code set <ledger> <CODE>` | Gives a ledger its code. gonk must list the ledger. |

`key new` writes only the key to standard output, so `ikigai-t3-adapter key new | pbcopy` puts it
on a Mac's clipboard. A key works for 90 days.

## Settings

Flat lines in `config.toml` in the ikigai config home (`~/.config/ikigai`, or the directory given
with `--config-home`):

| Key | Default | Meaning |
|---|---|---|
| `t3-adapter.port` | `1071` | The port on `127.0.0.1`. `0` takes any free one. |
| `t3-adapter.viewer` | `"t3-adapter"` | Who "assigned to me" means in T3. |
| `t3-adapter.gonk` | `"127.0.0.1:1062"` | The address and port of gonk's QUIC door. An IP address, not a host name. |
| `t3-adapter.cert-dir` | `"t3-adapter/gonk"` | The folder `ikigai-gonk client add` made: `client.crt`, `client.key` and `server.crt`. |
| `t3-adapter.server-cert` | `server.crt` in that folder | gonk's certificate, if it is somewhere else. |

A path starts from the config home, unless it is absolute or starts with `~/`.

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

Every change T3 asks for is refused: ledgers are read-only here. gonk would refuse it too, because
the certificate is enrolled to read. This program never uses gonk's own socket, which carries the
owner's whole authority.

It accepts only the gonk whose certificate is in the folder. If gonk gets a new certificate, copy its
`server.crt` there again.

It keeps no copy of what gonk said and opens a new connection for each of T3's queries, so a changed
grant shows at the next one, wider or narrower.

It gives gonk 10 seconds for a whole read, 5 of them to connect, and stops receiving once an answer
is over 1 MiB. At most four connections are open at once. Two things can still happen with a gonk that
misbehaves:

- gonk sends an answer in parts of at most 256 KiB. One that sent it as a single part could make this
  program take in up to 64 MiB before it refuses, for each of four reads at once: about 600 MB in all.
- One that lets this program in and never lets it ask anything keeps that connection open. T3 is
  still told after 10 seconds, but after four of these every query fails until gonk is restarted.

The key itself is not stored. `t3-adapter/key.json` in the config home, readable by you alone,
holds its SHA-256 and its expiry.

## Accessibility

[ACCESSIBILITY.md](ACCESSIBILITY.md) lists what this program says to people, how that is tested
and what is not tested yet.

## License

MIT OR Apache-2.0. The files under `crates/ikigai-t3-adapter/tests/t3/` are copied from T3 Code
under its own MIT license, which is beside them.
