# ikigai-t3-adapter

Shows [gonk](https://github.com/ikigai-rs/ikigai-gonk) ledgers in the Issues panel of
[T3 Code](https://github.com/pingdotgg/t3code), with no change to T3 and none to gonk. It reads, and
where the grant allows it, it can write comments, close or reopen items, and claim or release them;
see [Allow comments](#allow-comments), [Allow closing and reopening](#allow-closing-and-reopening)
and [Allow claiming and releasing](#allow-claiming-and-releasing).
Other changes are made on gonk's own page.

## If T3 says "Linear rejected the API key"

T3 says this for three different things. The first is what to expect after T3 is updated:

- **T3 no longer reads `T3CODE_LINEAR_API_URL`**, and sent the key to Linear itself. Go back to the
  release of T3 that worked, with `t3 update <version>` (T3's `docs/user/updating.md`), and see whether another one still reads it with
  [`scripts/t3-check`](#when-t3-changes) before you update again. The key opens nothing except this
  program on this machine, but it has been sent to Linear, so replace it all the same with
  `ikigai-t3-adapter key new`.
- **The key in T3 is not this program's current one.** Make a new one with
  `ikigai-t3-adapter key new` and paste it into T3's "Personal API key" field.
- **This program took T3 for a web page and refused it.** That happens if T3's server sends an
  `Origin`, `Cookie` or `Sec-Fetch-Site` header. Node's own `fetch`, which the supported releases
  use, sends none of them.

If a new key is rejected too, it is the first or the last, and another key will not help.

## Status

**It shows ledgers, their items and the comments on them.** It supports T3 Code `v0.1.17`
and `v0.1.18`, which send the same queries. Its newest release is on the
[releases page](https://github.com/ikigai-rs/ikigai-t3-adapter/releases).

On 2026-12-26 a person used it with T3 Code `v0.1.17`: T3 connected, the issue list loaded and items
opened. On 2026-12-29 a person used it with T3 Code `v0.1.17` again, found that it worked, and saw a
change refused. That day, with adapter `v0.1.0` and T3 Code `v0.1.17`, a person saw an issue with
its text, labels, claim and comments, and sent a comment with the arrow button. It arrived in gonk
under the adapter's certificate. Nobody has run it with `v0.1.18` yet. These have not been tried in T3 itself:

- a search by an item's number
- a second page of a list
- the order of comments past the newest 50
- an issue with more than 2 MiB of comments, which opens, and can be closed, reopened, claimed or
  released, only when gonk is `ledger-v0.28.6` or later: an older gonk sends an item whole, and the
  adapter reads at most 2 MiB of one answer
- starting a thread from an item
- using T3 with the keyboard alone
- closing or reopening an item, claiming or releasing it, choosing Deferred, or the label list:
  these features of `v0.2.0` have not been seen in T3's panel

## How it works

T3 Code reads issues from Linear. This program runs beside T3 on your machine and answers those
reads from gonk instead:

1. T3's server is started with `T3CODE_LINEAR_API_URL` naming this program's address on
   `127.0.0.1`.
2. T3 sends its Linear queries here, with a key this program made and you pasted into T3's Linear
   key field.
3. This program checks the request, reads gonk, and answers in Linear's shapes: a ledger is a
   team, and an item is an issue.

It supports T3 Code `v0.1.17` and `v0.1.18`. `T3CODE_LINEAR_API_URL` is a setting T3 uses for its own
tests and does not promise to keep. `scripts/t3-check` says whether T3's newest release still reads
it and still sends the same queries; see [When T3 changes](#when-t3-changes).

## Connect it

You need a running gonk. On anything but a Mac with Apple silicon you also need cargo, to build this
program with.

1. **Install it.** The [release](https://github.com/ikigai-rs/ikigai-t3-adapter/releases) has a signed
   and notarized binary for Macs with Apple silicon, with a SHA-256 sum and a build attestation.
   Download the archive and its `.sha256` into one folder, and check them there, with the release's tag
   in place of `<tag>`:

   ```sh
   shasum -a 256 -c ikigai-t3-adapter-<tag>-aarch64-apple-darwin.tar.gz.sha256
   gh attestation verify ikigai-t3-adapter-<tag>-aarch64-apple-darwin.tar.gz \
     --repo ikigai-rs/ikigai-t3-adapter \
     --signer-workflow ikigai-rs/.github/.github/workflows/release-binaries.yml
   ```

   Then unpack it and put `ikigai-t3-adapter` in a folder on your `PATH`. On any other machine, build
   it with cargo:

   ```sh
   cargo install --locked --git https://github.com/ikigai-rs/ikigai-t3-adapter --tag <tag> ikigai-t3-adapter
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

5. **Make the key and start.** `key new` prints the key once: keep it, because step 9 needs it.
   Leave `serve` running:

   ```sh
   ikigai-t3-adapter key new
   ikigai-t3-adapter serve
   ```

6. **Start T3's server** with the setting `serve` printed. `t3` is T3 Code's own command. The desktop
   app bundles it: see Settings, About, "t3 command". Otherwise install it as T3's own instructions
   say. `t3 --version` says which release it is. Choose a folder for T3's own data, here `~/t3-gonk`.
   Every `t3` command in these steps takes the same `--base-dir`. A new folder is a T3 of its own,
   without the projects and threads of the T3 you may use already:

   ```sh
   T3CODE_LINEAR_API_URL=http://127.0.0.1:1071/graphql t3 serve --base-dir ~/t3-gonk
   ```

   The setting must be there when the server starts: T3 reads it the first time it uses Linear, and
   not again until it is restarted. Without `--base-dir`, T3 uses `~/.t3`.

7. **Sign in to T3 itself.** T3 asks for a one-time token of its own. It is not this program's key.
   `t3 serve` prints a `Token:` and a `Pairing URL:` when it starts: use those first. If they were
   used or have expired, make new ones in another terminal, with the same folder:

   ```sh
   t3 pair --base-dir ~/t3-gonk
   ```

   It prints a `Pairing URL:`, a `Token:` and when it expires: five minutes on, and it works once.
   Open the URL, or paste the token into the "Pairing token" field of the page "Pair with this
   environment" and choose "Continue". If it says "No running T3 Code server found.", the server
   of step 6 is not running, or was started with another folder.

8. **Add a project in T3.** Choose "Add project", then "Local folder", and give the path of the
   folder you work in, such as `~/projects/my-app`. From a terminal, with the same folder as the
   server:

   ```sh
   t3 project add --base-dir ~/t3-gonk ~/projects/my-app
   ```

   Without `--base-dir`, the project is added to the T3 in `~/.t3`, not to this one.

9. **Give T3 the key and bind the project to a ledger.** In T3's settings, open "Source control &
   issues". Under "Issue trackers", the Linear row starts closed: open it with the arrow at its
   right, "Toggle Linear details". The key field and "Projects" are inside. Paste the key from
   step 5 into "Personal API key" and press Enter. There is no save button: the key is sent on Enter,
   or when the field loses focus. In "Projects", for your project, pick the ledger's code, such as
   `my-app (MYAPP)`, where it says "Not bound". The issues are under "Issues" in the sidebar, or
   "Open issues" in the command palette.

Steps 6 to 9 were written from T3's source at `v0.1.17` and `v0.1.18`, where they are the same.
The trial of 2026-12-26 went through them with `v0.1.17` but did not record their words. On
2026-12-29, with adapter `v0.1.0` and T3 Code `v0.1.17`, a person saw the "Pair with this environment" page, its
"Pairing token" field and "Continue" button; Settings, "Source control & issues", "Issue trackers",
the Linear row and its arrow, and "Personal API key". Once connected, the row said "Connected as
t3-adapter", then "1 project linked". Under "Projects", the project's row said "Not bound", and
its list offered `lantern (LANTERN)`. The person also saw "Issues" in the sidebar and the list.
Not seen on a screen: the `Token:` and `Pairing URL:` lines of `t3 serve`, the "Add project" and
"Local folder" choices and the path they ask for, `t3 project add`, the key sent on Enter with no
save button, "Open issues" in the command palette, and "t3 command" under Settings, About.

gonk may be stopped and started at any time. While it is down, T3 shows a sentence that says so, and
the next query after it is back is answered.

## Allow comments

With the steps above, T3 reads and writes nothing: a comment written in T3 is refused with a
sentence that says this program was given read access to the ledger, and that nothing was written.
To let T3 comment in a ledger, give the grant two more scopes for it, on gonk's machine:

```sh
ikigai-gonk client add t3-adapter --ledger my-app=read \
  --scope urn:cap:ledger:comment:my-app \
  --scope urn:cap:store:write:graph:urn:iki:ledger:graph:my-app
```

- That grant can comment in `my-app`, and cannot claim, release, close, file or edit there.
- A grant that exists already needs `--force`, which writes the whole new list: name every ledger
  again, with `=read`, and the two scopes for each ledger T3 may comment in. `--print` shows the
  result and writes nothing.
- gonk reads a changed grant at the next connection, and this program opens one for each request, so
  nothing needs a restart.

`ikigai-t3-adapter check` cannot tell whether comments are allowed, because gonk has no read that
says so, and `check` never writes a comment to find out. `ikigai-gonk client list` shows the grant.

**Whose name.** A comment from T3 is written by this program, not by the person at T3: gonk stamps
it with the certificate this program signs in with, as `urn:iki:host:gonk:client:` and the
certificate's fingerprint, and `ikigai-gonk client list` gives the name it was enrolled under.
Anyone who can type into that T3 writes under that one name. So enroll it under a name that says
who and where, such as `t3-dana-laptop`, and give each person and machine their own:

```sh
ikigai-gonk client add t3-dana-laptop --ledger my-app=read \
  --scope urn:cap:ledger:comment:my-app \
  --scope urn:cap:store:write:graph:urn:iki:ledger:graph:my-app
```

and point `t3-adapter.cert-dir` at the folder `gonk/quic/clients/t3-dana-laptop`.

**What a comment is sent as.** The text goes to gonk exactly as it was written: its line endings,
a leading `#`, `@` or `---`, quotes and backslashes. gonk is sent the item and the text and nothing
else, so no text can hand an item back, ask a question or claim another author. A comment that is
empty or only spaces is refused. A request is at most 64 KiB, so a comment must fit in that with the
rest of T3's request. The text is never written to the log.

**Sent once.** This program sends a comment once and never again. If gonk refuses it, or it is never
sent, T3 says that nothing was written. If the connection is lost, or gonk does not answer in time,
after the comment was sent, nobody knows whether gonk wrote it: T3 says that it may have been
written. Load the issue again to see before you write it a second time.

To stop comments, run `client add` again with `--force` and without the comment scope. Keep the
graph scope if closing and reopening are still allowed.

## Allow closing and reopening

Closing and reopening are off until the grant allows them. On gonk's machine, give a certificate
read access and these two scopes for each ledger whose items T3 may close or reopen:

```sh
ikigai-gonk client add t3-adapter --ledger my-app=read \
  --scope urn:cap:ledger:close:my-app \
  --scope urn:cap:store:write:graph:urn:iki:ledger:graph:my-app
```

To keep comments as well, include the comment scope from [Allow comments](#allow-comments). An
existing grant needs `--force`: name every ledger and every scope to keep. Reopening needs no scope
beyond these two. This grant cannot file, edit, claim or release, but closing an item releases its claim,
including another person's claim; the adapter never sends a release and refuses a close when its
latest read shows somebody else's claim or the item awaiting its dispatcher.

A close or reopen is recorded under this program's certificate, not the person at T3. The digest
guard checks for changes since this program's read immediately before the write; it cannot check
what the person saw on the screen earlier.

With gonk `ledger-v0.28.6` or later (ikigai-ledger 0.28.6), a close also sends the claim digest of
that same read, so a claim somebody makes between the read and the close refuses the close. T3 then
says who claimed the item and that nothing was closed, and the claim stays. With an older gonk there
is no such guard: if another person claims the item in the short moment between that read and the
close, the close can still succeed and end that claim. gonk records a comment naming whose claim
ended, and the item can be reopened.

Choose Done, Duplicate or Closed without work to close, and Open to reopen. Changing a closed
item's reason is done on gonk's page; reopen an item before closing it for another reason. A write
is sent once. If its answer is lost, load the issue again before trying.

## Allow claiming and releasing

Claiming and releasing are off until the grant allows them. On gonk's machine, give a certificate
read access and these two scopes for each ledger whose items T3 may claim:

```sh
ikigai-gonk client add t3-adapter --ledger my-app=read \
  --scope urn:cap:ledger:claim:my-app \
  --scope urn:cap:store:write:graph:urn:iki:ledger:graph:my-app
```

Neither scope works without the other. To keep comments, or closing and reopening, include their
scopes too; an existing grant needs `--force`, naming every ledger and every scope to keep. This
grant cannot file, edit or close.

- **Claim.** Choose yourself in the assignee menu, or the state Claimed. T3's menu offers only
  you, `t3-adapter.viewer`. The claim is taken with that name as its holder, recorded under this
  program's certificate.
- **Release.** Choose nobody in the assignee menu, or the state Open on a claimed item.
- **Only your own claim.** A claim is yours when gonk recorded it under this program's
  certificate, or recorded no certificate and its holder is `t3-adapter.viewer`. Anybody else's
  claim, even one under your name from another certificate, is neither taken nor released: T3 says
  who holds it, and nothing is sent to gonk. The release names the certificate it read, so if the
  claim changed hands in the meantime gonk refuses it, and the new claim stays.
- **Not every item can be claimed.** A closed item is not claimed: reopen it first. An item awaiting
  its dispatcher is claimed on gonk's page. If gonk says the item is not ready, or is offered to
  somebody waiting for it, T3 says so and nothing is written. This program never asks gonk to
  claim early or to take over a claim. gonk lets a certificate that can also close items claim one
  that is offered to somebody waiting, and says nothing of it. Leave out the close scope if people
  wait for items in that ledger.

**How long a claim lasts.** A claim from T3 lasts `t3-adapter.claim-lease`, 7 days unless set. T3's
menus cannot renew one: choosing yourself again on an item you hold clears the choice, which
releases it. For longer work, set a longer lease. A program that asks for the state Claimed on an
item you hold does renew it, for the whole lease from then. When the lease runs out, the item is not free by itself: gonk shows the lease as
expired, and the claim stays until it is released or another person takes it over on gonk's page.

## What T3 shows

| In T3 | In gonk |
|---|---|
| Team | A ledger |
| Issue, such as `MYAPP-12` | Item 12 of that ledger |
| Assignee | Whoever has claimed the item |
| State Open | An open item without a claim that is not deferred |
| State Deferred | An open deferred item without a claim |
| State Claimed | An open item with a claim, deferred or not |
| State Done or Duplicate | An item closed as `done` or `duplicate` |
| State Closed without work | An item closed for any other reason, or for none |
| Labels, comments | The same |
| Author, assignee, comment author | The name it was filed under, or the certificate it was filed with, by a name you can read |

Deferred items remain in the open list. Defer or resume an item on gonk's page; choosing Deferred
or choosing Open on a deferred, unclaimed item in T3 is refused without a write. Claiming or
closing a deferred item follows the usual rules.

"Assigned to me" is what `t3-adapter.viewer` has claimed, so set that to the name you claim items
with. What this program claims from T3 is claimed under that name, so it is found there too. When gonk supplies a closing date, T3 receives it as the completion date for an item closed as done, or the cancellation date for any other closing reason.

**Certificates by a name you can read.** gonk records what was written over QUIC with a certificate,
and with no author named, as `urn:iki:host:gonk:client:` and the 64 characters of that
certificate's fingerprint. T3 shows this program's own certificate as `t3-adapter.viewer`, and any
other as `client` and the first 12 characters of its fingerprint, such as `client 0123456789ab`, in
authors, assignees and comment authors. To see whose it is, run `ikigai-gonk client list` on gonk's
machine and find the certificate whose fingerprint begins with those 12 characters. The whole IRI
stays in the person's id, so two certificates are never shown as one person. An item or comment
filed with no author shows `ghost`, a name T3 supplies.

**Text is shown as it was written.** The program sends an item's body and comments to T3 unchanged,
and T3 shows them as Markdown. T3 removes unsafe HTML and links such as `javascript:`. It
may load pictures a body names, from wherever they are.

**Lists come in pages.** T3 asks for 50 at a time, and gonk is asked again for each page. An item that
changes between two pages can move, so one may be missing until the list is loaded again. A page that
cannot be continued says so.

**Comments start with the newest 50**, shown in order of time. T3's "Load older comments" brings the 50
before those. T3's tool that lets an agent read an issue reads the newest 50 only.

**A search** finds items with that text in the title or body. Searching for `12`, `#12` or `MYAPP-12`
also finds item 12, if the other filters allow it, and puts it on the first page. T3 sorts what it is
given by date, so it need not be at the top.

**The labels T3 offers** come from all open and closed items in the selected ledger. T3 asks for
up to 250 distinct names in alphabetical order and says when there are more. The adapter uses
one read of `urn:iki:store:graph-select` on that ledger's graph, included in the usual read grant.

**T3's pickers offer less than gonk has.** gonk has no list of people, so T3's assignee picker offers
you alone, and choosing you claims the item. You can filter by "Assigned to me" and no one else. A label T3 was not offered cannot be picked either.
A label that can be picked finds every item with it, however old.

**What gonk cannot be asked is refused, not ignored.** gonk's lists cannot be filtered by author or by
who was mentioned, so T3 shows a sentence that says so instead of a list that is not what you asked
for. An item gonk itself cannot read is left out, and a line where `serve` runs names it.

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

## If gonk refuses a read

T3 shows one of these sentences, chosen by the kind of refusal gonk sent and never by its words.
gonk's own words, which are written for whoever runs gonk, go to the log where `serve` runs, with T3's
operation and the ledger. Nothing is asked again by itself: a read that ran past gonk's budget would
cost gonk the same the second time.

| gonk's refusal | What T3 shows |
|---|---|
| Over budget, such as a query that ran past its time | gonk took too long to list these items. It may be busy: try again in a moment, or choose a narrower filter. |
| Retry after a time | gonk is too busy to list these items now. Try again in 3 seconds. |
| Denied | gonk at 127.0.0.1:1062 does not let this adapter list these items, and where the grant can be seen. |
| Unavailable | gonk could not be reached at 127.0.0.1:1062, the reason, and to check that gonk runs and was restarted after `ikigai-gonk client add`. |
| The connection lost during the answer | The connection to gonk at 127.0.0.1:1062 was lost before gonk could list these items. Try again in a moment. |
| Any other | gonk at 127.0.0.1:1062 could not list these items. The log where `ikigai-t3-adapter serve` runs has gonk's reason. |

For ledgers, labels and individual issues the sentences say "list its ledgers", "list the labels"
and "read this issue", respectively, without the narrower filter. A gonk that does not answer at all is said as before.
[ACCESSIBILITY.md](ACCESSIBILITY.md) lists every sentence this program says.

## When T3 changes

A new T3 release may change its queries, or stop reading `T3CODE_LINEAR_API_URL`.

- **A query this program does not know** is refused, with a sentence that names the releases it
  supports and says to update this program.
- **One of T3's queries in a new form** is still answered while it is valid. One line where `serve`
  runs says so, once for each new form: "T3 sent its operation `T3Issues` in a form T3 Code v0.1.17
  and v0.1.18 do not send. It is answered if it is valid, and refused with the reason if not." The comparison is of the parsed query, so spacing and comments do not
  count.
- **A query in a new form that is not valid** is refused, with the releases this program supports
  and the reason, such as the field it does not have.
- **A release that no longer reads the setting** cannot be seen from here: T3 sends the key to
  Linear and says "Linear rejected the API key". Check a release before you update T3:

  ```sh
  scripts/t3-check                  # T3's newest release
  scripts/t3-check --tag v0.1.18    # one release
  ```

  It reads the newest tag from where `https://github.com/pingdotgg/t3code/releases/latest` redirects,
  not from GitHub's API, and that release's `LinearApi.graphql` and `LinearApi.ts` from GitHub. It
  looks for the read `Config.String("T3CODE_LINEAR_API_URL")` outside comments, and fails with the
  difference in words if the queries changed or the setting is gone. It runs none of T3's code and
  posts nothing. T3's lines are printed without control characters. It needs `sh`, `curl`, `sed`,
  `tr`, `diff` and `cmp`.

## What does not work

- T3 can comment, close or reopen, and claim or release its own claims, only where the grant allows
  it. Filing and editing, and another person's claim, are done on gonk's own page.
- A comment from T3 carries this program's name in gonk, not the person's. See
  [Allow comments](#allow-comments).
- An item's history, reactions and attachments are empty, because gonk has none of them to give.
  Its closing date is empty when gonk sends none.
- T3's assignee picker offers only you, and lists cannot be filtered by author or by who was
  mentioned.
- Only T3 Code `v0.1.17` and `v0.1.18` are supported, and only `v0.1.17` has been run with it.

## Commands

| Command | What it does |
|---|---|
| `ikigai-t3-adapter key new` | Makes a key and prints it once. Any earlier key stops working at once. |
| `ikigai-t3-adapter serve` | Answers T3 until you stop it. |
| `ikigai-t3-adapter check` | Says which gonk, certificate, ledgers and codes `serve` would use, and that whether comments are allowed cannot be told without writing one. Changes nothing, and fails if gonk cannot be read. |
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
| `t3-adapter.claim-lease` | `"7d"` | How long a claim from T3 lasts, such as `"36h"` or `"P2D"`: from a minute to ten years. See [Allow claiming and releasing](#allow-claiming-and-releasing). |
| `t3-adapter.gonk-page` | `"http://localhost:1062"`, or the address and port of `t3-adapter.gonk` | Where gonk's own pages are, for the links T3 opens. A program from before this setting does not start with it. |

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

It answers only the 12 operations T3 `v0.1.17` and `v0.1.18` send, by their names. It makes at most three reads of
gonk for one request, waits 15 seconds for them together, and sends an answer of at most 4 MiB.

Changes other than comments, supported state updates, and claiming or releasing for yourself are
refused without reaching gonk. An
update containing another field is refused whole. A comment or state write is sent only to an item
of a ledger T3 is shown, at most one write per request, and gonk refuses it unless the grant allows
it. This program never uses gonk's own socket, which carries the owner's whole authority.

It accepts only the gonk whose certificate is in the folder. If gonk gets a new certificate, copy its
`server.crt` there again.

It keeps no copy of what gonk said and opens a new connection for each read, so a changed grant shows
at T3's next query, wider or narrower.

It gives gonk 10 seconds for a whole read, 5 of them to connect, and stops receiving once an answer
is over 2 MiB. At most four connections are open at once. Two things can still happen with a gonk that
misbehaves:

- gonk sends an answer in parts of at most 256 KiB. One that sent it as a single part could make this
  program take in up to 64 MiB before it refuses, for each of four reads at once: about 600 MB in all.
- One that lets this program in and never lets it ask anything keeps that connection open. T3 is
  still told after 10 seconds, but after four of these every query fails until gonk is restarted.

The key itself is not stored. `t3-adapter/key.json` in the config home, readable by you alone,
holds its SHA-256 and its expiry.

**What the key allows.** The key lets its presenter on this machine read what the grant reads,
comment where allowed, close or reopen where allowed, and claim or release this program's own
claims where allowed, as this program's certificate. A copied key cannot file or edit, and cannot
take or release another person's claim through this program. It is
accepted only on `127.0.0.1`, from something that is not a browser, for 90 days, and a new key
replaces it at once. A copied key can be used while `serve` runs; if it may have been copied, run
`ikigai-t3-adapter key new`.

## Accessibility

[ACCESSIBILITY.md](ACCESSIBILITY.md) lists what this program says to people, how that is tested
and what is not tested yet.

## License

MIT OR Apache-2.0. The files under `crates/ikigai-t3-adapter/tests/t3/` are copied from T3 Code
under its own MIT license, which is beside them.
