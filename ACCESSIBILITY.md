# Accessibility

How this repository approaches accessibility: what it emits that people read, the standard we
aim at, the evidence that exists today and what it does not cover, the barriers we know about,
and how to report one. It is a working agreement for contributors, maintainers and coding agents.
It is not a conformance claim, an Accessibility Conformance Report or a VPAT, and it is not legal
advice.

Adapted from the [ACCESSIBILITY.md template](https://github.com/mgifford/ACCESSIBILITY.md)
(MIT).

## Project information

| Field | Value |
|---|---|
| Project | ikigai-t3-adapter: a command-line program whose words appear in a terminal and in T3 Code's Issues panel |
| Published at | not published: runs locally |
| Owner | the maintainers of this repository |
| Report a barrier | [a GitHub issue](https://github.com/ikigai-rs/ikigai-t3-adapter/issues/new) |
| Private channel | [private vulnerability reporting](https://github.com/ikigai-rs/ikigai-t3-adapter/security/advisories/new), for anything security-sensitive |
| Target | WCAG 2.2 Level AA, for any page or terminal that presents this output |
| Status | Evaluation in progress. No conformance claim. |
| Last reviewed | 2026-12-24 |
| Next review | when the program connects to gonk and shows a ledger's items |

## Commitment

This program has no screen of its own. Its words reach a person through a terminal or through
another program's error message, often read aloud, with nothing around them to explain them. So
each refusal is a plain sentence that says what was wrong and, where the person can fix it, what
to do. Tests hold the sentences to their exact words where the table below says so.

## Scope

### In scope

What T3 Code receives, and shows as the detail of a failure, one sentence each:

| Kind | Example | Test |
|---|---|---|
| Expired key | This adapter's key expired on 2027-03-24. Run `ikigai-t3-adapter key new` and paste the new key into T3's Linear key field. | `tests/door.rs`, exact |
| Missing or wrong key | The key is missing or wrong. Run `ikigai-t3-adapter key new` and paste the new key into T3's Linear key field. | `tests/door.rs`, exact |
| No key file | There is no key yet. Run `ikigai-t3-adapter key new`. | `tests/door.rs`, exact |
| A damaged key file | The key file /home/robin/.config/ikigai/t3-adapter/key.json cannot be used: its digest is damaged. Run `ikigai-t3-adapter key new` to replace it. | `src/key.rs`, in part |
| A key file that could not be read just now | The key file, its path, "could not be read just now", the system's reason, and: Your key may still be good, so try again. | `tests/door.rs` and `tests/program.rs`, exact except the path and the reason |
| Too many connections | This adapter has 64 connections open, the most it serves at once. Try again in a moment. | `tests/door.rs`, exact |
| A caller that is not T3: host name, browser, method, path, content type | This adapter does not answer web pages, only T3 Code's server. | `tests/door.rs`, exact |
| A request that is too large, or is not GraphQL | The request is larger than 64 KiB, the most this adapter reads. | `tests/door.rs`, exact |
| A request that was cut off or took too long | The request took longer than 10 seconds to arrive. | none |
| A query that is too deep, too wide or malformed | The query nests 16 levels deep, and this adapter answers at most 15. | `tests/door.rs`, exact |
| A query with too many brackets | The query has 401 opening brackets, and this adapter reads at most 128. | `tests/program.rs`, in part |
| A query whose values nest too deep, or are too many or too long | The query comes to more than 2000 values once its variables are written out. | `tests/program.rs`, exact |
| A query the schema does not have | The GraphQL library's own sentence, which names the field. | `tests/operations.rs`, in part |
| A change to a ledger | gonk ledgers are read-only through T3. Make this change on gonk's own page. | `tests/operations.rs`, exact |
| A read this version lacks | This version of ikigai-t3-adapter lists ledgers only. It cannot show their items yet. | `tests/operations.rs`, exact |
| A page size out of range | `first` must be from 1 to 250. | `tests/operations.rs`, exact |
| gonk could not answer | This version of ikigai-t3-adapter cannot connect to gonk yet. | `tests/program.rs`, exact |
| This program failed | Reading the ledgers from gonk failed. The answer could not be written as JSON. | none |

What the terminal shows, all of it on standard error except the key, `--help` and `--version`:

| Kind | Example | Test |
|---|---|---|
| The start: version, address, what to set for T3, the key's expiry, what is missing | Listening at http://127.0.0.1:1071/graphql | `tests/program.rs`, exact except the dates |
| A new key, and what to do with it | This is the only time the key is shown. Paste it into T3's Linear key field. | `tests/program.rs`, in part |
| A setting that is refused | `t3-adapter.bind` is not a setting of this program, which reads t3-adapter.port and t3-adapter.viewer. | `tests/program.rs` and `src/config.rs`, in part |
| A command that is not known, with the usage text | `start` is not a command. | `tests/program.rs`, exact |
| A port that could not be opened | 127.0.0.1:1071 could not be opened, and the system's reason | `tests/program.rs`, in part |
| A setting written another way | `[t3-adapter]` is not written as this program reads its settings. Write each on a line of its own, such as `t3-adapter.port = 1071`. | `src/config.rs`, exact |
| A connection that could not be accepted | A connection could not be accepted, the system's reason, and: This is said once, until a minute passes without it. | `tests/program.rs`, exact except the reason |
| A system service that failed | The program could not start its threads, and the system's reason | none |
| Ledgers left out because T3 reads 250 at most | T3 reads at most 250 ledgers, so these are not shown: a, b. | none |

### Not ours to fix, still ours to report

- How T3 Code presents a failure: its panel, its colors and whether a failure is announced. T3
  shows every 401 and 403 as "Linear rejected the API key" and drops our sentence, so a person who
  has to recover from something else is never answered with either.

### Not currently in scope

- The words in a person's own ledgers, which are shown as written.

## The rules that output follows

One sentence or two per refusal, naming what was wrong and what to do. No meaning carried by
color, symbols, alignment or layout; the program prints no color at all. No terminal control
characters from outside text: they are written as escapes. Dates as year, month and day. American
English.

## Conformance status

No conformance claim. The output has been tested for its words, and not with assistive technology.

## Evidence

| Check | Result | Evidence |
|---|---|---|
| Refusals over HTTP are the exact sentences above | Pass | `cargo test --test door --test operations`, for the rows marked exact |
| Terminal text is the sentences above | Pass | `cargo test --test program`, for the parts the table names |
| Outside text cannot send control characters to the terminal | Pass | the documentation test on `plain` in `src/text.rs` |
| No meaning carried by color | Pass | the program emits no color or style codes: `grep -rn '\\x1b\|\\u{1b}' crates/*/src` finds only the example in `text.rs` that escapes one |
| Terminal text read by a screen reader | Blocked | no screen-reader session has been run |
| Sentences heard in T3 Code's panel with a screen reader | Blocked | T3 Code has not been run against this program yet |

**No screen reader has been used on any of this output.**

## Known limitations

- A sentence for a missing or wrong key, or for a caller taken for a web page, is replaced by T3's
  "Linear rejected the API key". The README says what that can mean and what to do.
- The key is 59 characters and is meant to be copied, not read. Piping `key new` to a clipboard
  command avoids selecting it in a terminal.

## Contributor requirements

A pull request that adds output people read lists it under "In scope" above, pins it in a test,
and fills the pull request's `## Accessibility` section with a result for every check: Pass, Fail
or Blocked, with its evidence.

## Reporting a barrier

[Open an issue](https://github.com/ikigai-rs/ikigai-t3-adapter/issues/new) and put "accessibility"
in its title. Useful details: what you were trying to do, what happened and what you expected,
whether you found a way around it, and your tools and any assistive technology, if you are
comfortable sharing them. You never need to disclose a disability.

Anything security-sensitive, or anything you would rather not post publicly, goes through
[private vulnerability reporting](https://github.com/ikigai-rs/ikigai-t3-adapter/security/advisories/new).
If neither route works for you, say so in whichever you can reach and we will find another.

## Ownership and review

The maintainers of this repository own this file and review it with every change to output people
read.

### Change history

- 2026-12-24: first version, for the local door, the key and the first query.
- 2026-12-24: sentences for a full door, a key file that could not be read, values that nest or
  multiply, and settings written another way; three sentences that were missing.

## References

- [WCAG 2.2](https://www.w3.org/TR/WCAG22/)
- [ikigai-cli's ACCESSIBILITY.md](https://github.com/ikigai-rs/ikigai-cli/blob/main/ACCESSIBILITY.md), the model this file follows
