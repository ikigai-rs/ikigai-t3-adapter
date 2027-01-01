# Changelog

Every change a person running this program would notice goes here, newest first, under the release
that carries it.

## Unreleased

## 0.3.0 (2026-12-31)

**Upgrade from older versions:** replace the program and start it again. The key, the ledger codes,
the settings, the certificate and the grant stay as they are, from 0.1.0 or 0.2.0. What is new here
needs gonk `ledger-v0.28.6` or later; this program still works with an older gonk, without it.

- With gonk `ledger-v0.28.6` or later, a close from T3 is refused when somebody claimed the item
  after the adapter's read and before the close, and T3 says who claimed it and that nothing was
  closed. The claim stays. The adapter sends the claim digest of the read it already makes,
  `if_claim_digest`, only when gonk's close contract lists it; an older gonk is closed as before.
- With gonk `ledger-v0.28.6` or later, an issue with more than 2 MiB of comments can be closed,
  reopened, claimed and released from T3: the read before each write leaves the comments out.
  Nothing persisted changes.
- An issue with more than 2 MiB of comments opens in T3, and its older comments load a page at a
  time, when gonk carries ikigai-ledger 0.28.6 or later (`ledger-v0.28.6`). The adapter reads the
  item without its comments and the newest 100 of them, then each older page as T3 asks for it.
  With an older gonk an issue is read whole, as before, and one larger than 2 MiB still cannot be
  opened. A single comment larger than 2 MiB is refused with a sentence that says so. Nothing
  persisted changes.
- The README records the T3 steps seen on 2026-12-29 and explains the `ghost` author.

## 0.2.0 (2026-12-30)

**Upgrade from older versions:** replace the program and start it again. The key, the ledger codes,
the settings and the certificate stay as they are, and an existing grant does exactly what it did.
Closing and claiming stay off until the grant allows them: see "Allow closing and reopening" and
"Allow claiming and releasing" in the README. Reload T3's page to see the new states.

- Open, unclaimed deferred items appear as Deferred in T3's open list. Defer and resume them in
  gonk; choosing Deferred or choosing Open on an unclaimed deferred item in T3 writes nothing.
  Claimed and closed states take precedence.
- The label picker now finds labels even if only older issues use them. It covers open and
  closed issues across the ledger and tells T3 when there are more than 250 distinct labels.
- With a grant explicitly allowing it, T3 can claim an item for `t3-adapter.viewer`, from the
  assignee menu or the state Claimed, and release it, by choosing nobody or the state Open.
  The menu offers only the viewer. Somebody else's claim, even under the viewer's name from another
  certificate, is refused with a sentence that names the holder, before anything is sent. A
  release names the certificate it read, so a claim that changed hands meanwhile is not dropped.
  T3's menus cannot renew a claim: choosing yourself again releases it. Nothing is sent with `takeover` or `early`. See "Allow claiming
  and releasing" in the README.
- New setting `t3-adapter.claim-lease`, 7 days unless set: how long a claim from T3 lasts. An
  expired lease does not free the item; gonk shows it as expired. Nothing persisted changes, and an
  existing grant does exactly what it did.
- Certificates are shown by names people can read: this program's own as `t3-adapter.viewer`, and
  any other as `client` and the first 12 characters of its fingerprint, in authors, assignees and
  comment authors. The whole IRI stays in the id.
- The README's "What the key allows" says again what a copied key cannot do.
- T3 receives the closing date when gonk supplies one.
- With a grant explicitly allowing it, T3 can close an item as done, duplicate or without work,
  and reopen it. The adapter checks the current claim and dispatcher hand-back, sends the item
  digest as a write guard, and reports an uncertain outcome if the answer is lost. Claims can still
  arrive in the short gap after that read; gonk records whose claim ended. Existing read and
  comment-only grants cannot close or reopen. See "Allow closing and reopening" in the README.

## 0.1.0 (2026-12-29)

The first release. The entries are newest first, so an early one may describe what a later one
changed.

- A comment can be written on an item from T3's Issues panel, in a ledger whose grant allows it.
  It is the only change T3 can make; every other change is still refused, and the sentence now says
  that comments work and the rest is done on gonk's page. The text goes to gonk exactly as written,
  with the item and nothing else, once, and never again. T3 is told when nothing was written, and
  when the connection was lost after the comment was sent, so that it may have been written. A
  certificate enrolled to read, as every one so far, goes on working: a comment is refused with a
  sentence that names the README's "Allow comments" section. Nothing changes until the grant does.
- `check` says that it cannot tell whether comments are allowed, because gonk has no read that says
  so. The refusal of a request over 64 KiB says that a comment must fit in it.
- T3 Code `v0.1.18` is supported beside `v0.1.17`: it sends the same queries. Every sentence that
  names a release names both.
- When T3 sends one of its operations in a form neither release sends, it is answered while it is
  valid, and one line where `serve` runs says so, once for each new form. One that is not valid is
  refused with the supported releases and the library's reason. An operation T3 does not send is
  refused with a sentence that says to update this program.
- `scripts/t3-check` says whether T3's newest release, or one named, still sends the same queries
  and still reads `T3CODE_LINEAR_API_URL`, and fails with the difference in words if not. It looks
  for the read `Config.String("T3CODE_LINEAR_API_URL")` outside comments, prints T3's lines without
  control characters, reads the newest tag from GitHub's `releases/latest` redirect instead of its
  API, and retries each download itself, because curl's `--retry` can report success on a 404.
- The README starts with what "Linear rejected the API key" means, and has the steps in T3 itself:
  starting its server, signing in with its `Token:` or `t3 pair`, adding a project with the same
  `--base-dir`, opening the Linear row, sending the key with Enter, binding the project to a ledger
  and finding "Issues". It
  says what was tried with T3 `v0.1.17` and what was not.
- A release workflow builds, signs and notarizes a binary for each `v*` tag.

- A read gonk refuses is told to T3 in a sentence a person can act on, chosen by the kind of the
  refusal: over budget, such as a slow query, too busy, denied, not available, a connection lost, or
  another reason. gonk's own words, such as "Narrow the query", are no longer shown in T3. They go to
  the log, with T3's operation and the ledger, and to `check` and `code set`. A refused read is not
  made again.
- `serve` answers T3 Code `v0.1.17` on `127.0.0.1`. It checks the host name, refuses web pages,
  and needs the key.
- It reads gonk over QUIC with a certificate enrolled by `ikigai-gonk client add`, and gives T3
  each ledger that certificate may read as a team.
- T3 shows the items of a ledger as issues, with their state, labels, claim, text and comments. Lists
  can be filtered by state, by label and to what you have claimed, searched, sorted and paged.
  Searching for an item's number also finds that item, on the first page. Comments start with the
  newest.
- A filter gonk cannot be asked for, such as the author, is refused with a sentence. So are a page that
  cannot be continued and an operation T3 `v0.1.17` does not send.
- One request makes at most three reads of gonk, and its answer is at most 4 MiB. An answer of gonk's
  may be 2 MiB.
- Each ledger gets a short code that T3 accepts, such as `MYAPP` for `my-app`, and keeps it for good
  in `t3-adapter/codes.toml`. `code set` gives one to a ledger whose name makes none, or the same as
  another's. The file may be a link. If it is lost or loses a code while `serve` runs, T3 is told and
  nothing is written; at a start without it, a line says so.
- `check` says which gonk, certificate, ledgers and codes `serve` would use, and `serve` says the
  same when it starts.
- gonk may be down when it starts, and may be restarted while it runs. T3 is told in a sentence, and
  the next query tries again. A ledger added to the certificate's grant, or taken from it, shows at
  the next query. If gonk has a new certificate, a sentence says to copy it.
- New settings: `t3-adapter.gonk`, `t3-adapter.cert-dir`, `t3-adapter.server-cert`, and
  `t3-adapter.gonk-page`, which says where the links T3 opens lead. A program from before
  `t3-adapter.gonk-page` does not start while that line is in `config.toml`. A private key
  that others on the machine can open stops the start.
- `key new` makes the key T3 sends, prints it once and keeps only its SHA-256 and its expiry, 90
  days on. An expired key is answered with a sentence that says how to replace it.
- It serves 64 connections at once and says when it is full. It refuses a query whose fragments or
  variables make it nest too deep or grow too large.
- A `t3-adapter` setting that is unknown, or written as a table or with quotes, stops the start.
- Every change T3 asks for is refused with a sentence: ledgers are read-only through T3.
