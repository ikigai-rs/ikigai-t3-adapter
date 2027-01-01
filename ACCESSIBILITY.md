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
| Published at | [a GitHub release](https://github.com/ikigai-rs/ikigai-t3-adapter/releases); runs locally |
| Owner | the maintainers of this repository |
| Report a barrier | [a GitHub issue](https://github.com/ikigai-rs/ikigai-t3-adapter/issues/new) |
| Private channel | [private vulnerability reporting](https://github.com/ikigai-rs/ikigai-t3-adapter/security/advisories/new), for anything security-sensitive |
| Target | WCAG 2.2 Level AA, for any page or terminal that presents this output |
| Status | Evaluation in progress. No conformance claim. |
| Last reviewed | 2026-12-29 |
| Next review | when T3 Code's panel has been heard with a screen reader |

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
| A request that is too large, or is not GraphQL | The request is larger than 64 KiB, the most this adapter reads, so nothing in it was read or written. A comment must fit in that, with the rest of T3's request. | `tests/door.rs`, exact |
| A request that was cut off or took too long | The request took longer than 10 seconds to arrive. | none |
| A query that is too deep, too wide or malformed | The query nests 16 levels deep, and this adapter answers at most 15. | `tests/door.rs`, exact |
| A query with too many brackets | The query has 401 opening brackets, and this adapter reads at most 128. | `tests/program.rs`, in part |
| A query whose values nest too deep, or are too many or too long | The query comes to more than 2000 values once its variables are written out. | `tests/program.rs`, exact |
| A query the schema does not have | This adapter, for T3 Code v0.1.17 and v0.1.18, cannot answer this query: and the GraphQL library's own sentence, which names the field, such as Unknown field "favoriteColor" on type "User". | `tests/operations.rs`, exact for one; in part for a filter |
| Choosing Deferred | Defer this item in gonk, so nothing was written. | `deferred_state_refusals_and_other_transitions`, exact |
| Choosing Open on an unclaimed deferred item | Resume this item in gonk, so nothing was written. | `deferred_state_refusals_and_other_transitions`, exact |
| An unsupported change | Through T3, a gonk ledger takes comments and supported state changes only. Make this change on gonk's own page. | `tests/operations.rs`, exact |
| A closing date | T3 receives the date supplied by gonk as completion for done, or cancellation for another closing reason. | `closing_dates_follow_the_closing_reason`; `each_workflow_state_is_the_one_the_item_is_in` covers absent dates |
| A claim or a release of somebody else's claim, from the menu or the state | This item is claimed by sam, so nothing was written. Only they can release it, on gonk's page. | `another_persons_claim_is_never_taken_or_released`, exact; `t3_claims_renews_and_releases_its_own_claims_with_the_smallest_grant`, exact |
| The same, for a claim under the viewer's own name from another certificate | This item is claimed by robin from another certificate, client fedcba987654, so nothing was written. Only they can release it, on gonk's page. | `another_persons_claim_is_never_taken_or_released`, exact |
| A claim of an item awaiting its dispatcher | This item awaits its dispatcher, so nothing was written. Claim it on gonk's page. | `a_claim_is_refused_where_a_close_would_be`, exact |
| A claim of a closed item | A closed item cannot be claimed, so nothing was written. Reopen it first. | `a_claim_is_refused_where_a_close_would_be`, exact |
| Somebody other than the viewer chosen as assignee | Only robin can be assigned, which claims the item on gonk, so nothing was written. | `a_claim_is_refused_where_a_close_would_be`, exact |
| A claim grant missing | This program does not have the right to claim or release items in `my-app`, so nothing was written; see Allow claiming and releasing in the README. | `gonks_refusal_of_a_claim_is_a_sentence_a_person_can_act_on` and `t3_comments_with_the_comment_grant_and_can_do_nothing_else`, exact |
| A claim of an item that is not ready | This item is not ready to be claimed, so nothing was written. Its page on gonk says what it waits for. | `gonks_refusal_of_a_claim_is_a_sentence_a_person_can_act_on`, exact |
| A claim of an item offered to a waiter | This item is offered to somebody waiting for it, so nothing was written. Its page on gonk says until when. | `gonks_refusal_of_a_claim_is_a_sentence_a_person_can_act_on`, exact |
| A claim of an item closed meanwhile | This item was closed, so nothing was written. Load the issue again. | `gonks_refusal_of_a_claim_is_a_sentence_a_person_can_act_on`, exact |
| A claim or release whose claim changed hands meanwhile | The claim changed hands or ended, so nothing was written. Load the issue again to see who holds it. | `a_release_raced_by_a_new_holder_does_not_drop_the_new_claim`, exact |
| A certificate's name, as author, assignee or comment author | This program's own is `t3-adapter.viewer`, such as robin; another is `client` and the first 12 characters of its fingerprint, such as client fedcba987654. | `certificates_are_shown_by_names_people_can_read_and_keep_their_ids`, exact; `t3_claims_renews_and_releases_its_own_claims_with_the_smallest_grant`, in part |
| A close of somebody else's claim | This item is claimed by sam, so nothing was written. Release the claim on gonk's page first. | `refuses_states_that_cannot_be_changed_without_writing`, exact |
| A close of an item awaiting its dispatcher | This item awaits its dispatcher, so nothing was written. Close it on gonk's page. | `refuses_states_that_cannot_be_changed_without_writing`, exact |
| A closed item moved to another closed state | Reopen the item first, so nothing was written. | `refuses_states_that_cannot_be_changed_without_writing`, exact |
| A state change whose item was not found | The issue `MYAPP-99` was not found in the ledgers T3 is shown, so nothing was written. | `state_change_missing_or_unreadable_item_is_not_sent`, exact |
| A state change not sent | The reason, then: The state change was not sent, so nothing was written. | `state_change_missing_or_unreadable_item_is_not_sent`, exact |
| A close grant missing | This program does not have the right to close or reopen items in `my-app`, so nothing was written; see Allow closing and reopening in the README. | `state_write_outcomes_never_retry` and `t3_comments_with_the_comment_grant_and_can_do_nothing_else`, exact |
| A digest that no longer matches | The item changed, so nothing was written; load the issue again. | `state_write_outcomes_never_retry`, exact |
| A close refused because somebody claimed the item after the read (gonk `ledger-v0.28.6` or later) | sam claimed this item just now, so nothing was closed. | `a_claim_made_between_read_and_close_is_named_and_nothing_is_closed`, exact; `a_claim_made_after_the_read_refuses_the_close_or_ends_on_an_older_gonk`, exact, from the real gonk's refusal |
| The same, when the item was handed back to its dispatcher after the read | This item was handed back to its dispatcher just now, so nothing was closed. | `a_claim_made_between_read_and_close_is_named_and_nothing_is_closed`, exact |
| The same, when the claim ended or changed in another way | Who holds this item changed just now, so nothing was closed. Load the issue again. | `a_claim_made_between_read_and_close_is_named_and_nothing_is_closed`, exact |
| A close condition that does not hold | The item's close condition did not hold, so nothing was written; check it on gonk's page. | `state_write_outcomes_never_retry`, exact |
| Another state write refusal | gonk refused the state change, so nothing was written. Check the adapter's log for its reason. | `state_write_outcomes_never_retry`, exact |
| A state write sent without an answer | The state change was sent and may have been written. Load the issue again before trying again. | `state_write_outcomes_never_retry`, exact |
| A state write whose request timed out after starting | The state change may have been written. Load the issue again before trying again. | `a_state_write_that_times_out_may_have_been_written`, exact |
| A second write in one request | One request writes at most once, so nothing more was written. | `one_request_makes_at_most_one_state_write`, exact |
| A state write waiting too long for a place | gonk had no place for the state change in time. Try again in a moment. The state change was not sent, so nothing was written. | `a_state_write_waiting_for_a_place_is_not_sent`, with the suffix tested by `state_change_missing_or_unreadable_item_is_not_sent` |
| An empty comment | A comment cannot be empty or only spaces, so nothing was written. Write some text first. | `tests/operations.rs`, exact |
| A comment with no issue | A comment needs the `issueId` of its issue, so nothing was written. | `tests/operations.rs`, exact |
| A comment on an issue T3 is not shown, or on a comment's id | The issue `MYAPP-99` was not found in the ledgers T3 is shown, so nothing was written. | `tests/operations.rs`, exact |
| A comment whose issue could not be read | A sentence about gonk from this table, and: The comment was not sent, so nothing was written. | `tests/operations.rs`, exact |
| A comment that never reached gonk | gonk did not answer at 127.0.0.1:1062. Check that it is running there, then try again. The comment was not sent, so nothing was written. Or another sentence about gonk from this table before the last. | `tests/operations.rs`, exact; `tests/quic.rs`, in part |
| A second comment in one request | One request writes one comment at most, so the second in this request was not sent. | `tests/operations.rs`, exact |
| A comment with a grant to read | This program was given read access to the ledger `my-app` and not the right to comment in it, so nothing was written. The section "Allow comments" of ikigai-t3-adapter's README says how to allow it. | `tests/quic.rs`, exact; `tests/real_gonk.rs`, exact, against the released gonk |
| A comment on an issue gonk no longer has | gonk has no such issue now, so nothing was written. Load the issue again. | `tests/quic.rs`, exact |
| A comment gonk is too busy for | gonk is too busy to take a comment now, so nothing was written. Try again in 3 seconds. | `tests/quic.rs`, exact |
| A comment gonk refused for another reason | gonk at 127.0.0.1:1062 refused the comment, so nothing was written. The log where `ikigai-t3-adapter serve` runs has gonk's reason. | `tests/quic.rs`, exact |
| A comment that was sent, and the connection was lost | The connection to gonk at 127.0.0.1:1062 was lost after the comment was sent, so it may have been written. Load the issue again to see whether it was, before you write it a second time. | `tests/program.rs` and `tests/quic.rs`, exact |
| A comment that was sent, and gonk did not answer in time | gonk at 127.0.0.1:1062 did not answer after the comment was sent, so it may have been written. Load the issue again to see whether it was, before you write it a second time. Or "gonk did not answer within 15 seconds" before "after". | `tests/quic.rs` and `tests/operations.rs`, exact |
| A comment that was sent, and gonk answered with an error it does not type | gonk at 127.0.0.1:1062 answered with an error after the comment was sent, so it may have been written. Load the issue again to see whether it was, before you write it a second time. | none |
| A comment that waited too long for a place to be sent | gonk had no place for the comment within 15 seconds. Try again in a moment. The comment was not sent, so nothing was written. | none |
| An operation T3 does not send | T3 sent the query `X`, which T3 Code v0.1.17 and v0.1.18 do not send, so this adapter does not answer it. If T3 was updated, update this adapter too. | `tests/operations.rs`, exact |
| An operation without a name | T3 Code v0.1.17 and v0.1.18 name every operation they send, and this one has no name, so this adapter does not answer it. | `tests/operations.rs`, exact |
| An issue or comment that is not there, or is in a ledger T3 is not shown | The issue `MYAPP-99` was not found in the ledgers T3 is shown. | `tests/items.rs`, exact |
| A code T3 is not shown | T3 is shown no ledger with the code `X`. It is shown those that have a code and that gonk lets this adapter read. | `tests/items.rs`, exact |
| A filter gonk has no answer for | The gonk adapter cannot filter by author: gonk's list of items has no author filter. | `tests/items.rs`, exact |
| A filter in a form T3 does not send | Labels are filtered by `some.name.eq` and nothing else. | `tests/items.rs`, exact |
| A name or label gonk cannot be asked for | gonk cannot be asked for the label `a,b`. | `tests/items.rs`, exact |
| A page that cannot be continued | This list cannot be continued: the cursor is not one this adapter gave for it. Load the list again. | `tests/items.rs`, exact |
| A list asked for each issue's text, or comments in another order | A list of issues has no `description`. Ask for one issue at a time. | `tests/items.rs`, exact |
| A query that needs too many reads | This query needs more than 3 reads of gonk, the most this adapter makes for one. | `tests/items.rs`, exact |
| An answer that would be too large | The answer comes to more than 4096 KiB, the most this adapter sends. | `tests/items.rs`, exact |
| A page size out of range | `first` must be from 1 to 250. | `tests/operations.rs`, exact |
| gonk did not answer | gonk did not answer at 127.0.0.1:1062. Check that it is running there, then try again. | `tests/quic.rs`, exact |
| gonk could not be reached, or was not available to a read | gonk could not be reached at 127.0.0.1:1062, the reason, and: Check that it is running there, and that it was restarted after `ikigai-gonk client add`. | `tests/quic.rs`, exact except the reason; `tests/program.rs`, exact |
| gonk refused this program's connection | gonk at 127.0.0.1:1062 refused this adapter, the reason, and: On gonk's machine, `ikigai-gonk client list` names the grant of this certificate, and `gonk/grants.json` in gonk's config home has the ledgers of each grant. | none |
| gonk ran past its budget for a read | gonk took too long to list these items. It may be busy: try again in a moment, or choose a narrower filter. For the ledgers or one issue, "list its ledgers" or "read this issue", without the filter. | `tests/program.rs`, exact |
| gonk asked to be asked later | gonk is too busy to list these items now. Try again in 3 seconds. | `tests/program.rs`, exact |
| gonk denied a read | gonk at 127.0.0.1:1062 does not let this adapter list these items. On gonk's machine, `ikigai-gonk client list` names the grant of this certificate, and `gonk/grants.json` in gonk's config home has the ledgers of each grant. | `tests/program.rs` and `tests/quic.rs`, exact |
| The connection was lost during an answer | The connection to gonk at 127.0.0.1:1062 was lost before gonk could list these items. Try again in a moment. | `tests/quic.rs`, exact |
| gonk refused a read for a reason this program does not know | gonk at 127.0.0.1:1062 could not list these items. The log where `ikigai-t3-adapter serve` runs has gonk's reason. | `tests/program.rs`, exact |
| gonk has another certificate | What answers at 127.0.0.1:1062 is not the gonk this adapter knows: its certificate is not the one in /home/robin/.config/ikigai/t3-adapter/gonk/server.crt. If gonk got a new certificate, copy its `server.crt` there again. | `tests/quic.rs`, exact |
| A ledger or item name gonk cannot be asked for | gonk at 127.0.0.1:1062 answered with an error, and the reason | none |
| An answer from gonk that is too large | gonk's answer is larger than 2048 KiB, the most this adapter reads. | `tests/quic.rs`, exact |
| One comment larger than the adapter reads, on a gonk with comment pages (ikigai-ledger 0.28.6 and later). On an older gonk the whole item is one answer, and the sentence above is shown | A comment of this issue is larger than 2048 KiB, the most this adapter reads, so T3 cannot show it or the comments before it. Read them on gonk's page. | `tests/quic.rs`, exact |
| The issue was deleted while its comments were being read | gonk has no such issue now. Load the issue again. | none |
| An answer from gonk that this version cannot read | gonk's list of the items in `my-app` cannot be read: it is in format 2. This version of ikigai-t3-adapter may be too old for that gonk. | `tests/quic.rs`, exact except the reason |
| gonk is too slow for all who ask | gonk did not answer within 15 seconds. Try again in a moment. | `tests/operations.rs`, exact |
| A codes file that is gone, or has lost a code, while it runs | The codes file, its path, "no longer says that APP is the code of `my-app`, which it said before", and: Nothing was written. Bring the file back. If it is back already, start this program again. Without the file, ledgers may get other codes, and T3 may show one ledger for another. | `tests/program.rs`, exact |
| A certificate that is missing, or a codes file that cannot be used, while it runs | The terminal's sentence, below | as below |
| This program failed | Reading from gonk failed. The answer could not be written as JSON. | none |

What the terminal shows, all of it on standard error except the key, `--help` and `--version`:

| Kind | Example | Test |
|---|---|---|
| The start: version and supported T3, such as "for T3 Code v0.1.17 and v0.1.18.", address, what to set for T3, the key's expiry | Listening at http://127.0.0.1:1071/graphql | `tests/program.rs`, exact except the dates |
| The start and `check`: which gonk and which certificate | gonk is at 127.0.0.1:1062. The certificate is /home/robin/.config/ikigai/t3-adapter/gonk/client.crt, with the fingerprint, and its 64 hexadecimal digits | `tests/program.rs`, exact |
| The start and `check`: a ledger that is shown, or that there is none | T3 shows the ledger `my-app` as MYAPP. | `tests/program.rs`, exact |
| The start and `check`, with no codes file | There is no codes file /home/robin/.config/ikigai/t3-adapter/codes.toml, so every ledger gets a new code. If T3 has shown your ledgers before, stop this program and bring the file back first. | `tests/program.rs`, exact |
| The start without gonk | A sentence about gonk from the table above, gonk's own words after "gonk said:" if it gave any, and: T3's next query tries again. | `tests/program.rs`, in part |
| A read gonk refused, while it runs | T3's `T3Issues` could not read the ledger `my-app`, because gonk said: and gonk's own words, or "the list of ledgers" for that read | `tests/program.rs`, exact |
| A state change gonk refused, while it runs | T3's `T3IssueUpdate` could not change the state in the ledger `my-app`, because gonk said: and gonk's own words | `a_state_refusal_is_logged_without_control_characters`, in part |
| A comment that was not written, while it runs | T3's `T3CommentCreate` could not comment in the ledger `my-app`, because gonk said: and gonk's own words, never the comment's text | `tests/program.rs`, in part |
| `check`: whether comments are allowed | Whether gonk lets T3 comment in each of these ledgers cannot be told without writing a comment, which `check` never does. On gonk's machine, `ikigai-gonk client list` shows this certificate's grant. | `tests/program.rs`, exact |
| A ledger whose name makes no code | `2026` is not shown: its name makes no code, because a code starts with a letter. Give it one with `ikigai-t3-adapter code set 2026 <CODE>`. | `src/codes.rs` and `tests/program.rs`, exact |
| Ledgers whose names make the same code | `my-app` and `my_app` are not shown: their names make the same code, MYAPP. Give one of them another with `ikigai-t3-adapter code set my-app <CODE>`. | `src/codes.rs` and `tests/program.rs`, exact |
| A ledger whose code belongs to another | `myapp` is not shown: its name makes the code MYAPP, which belongs to `my-app`. Give it another with `ikigai-t3-adapter code set myapp <CODE>`. | `src/codes.rs`, exact |
| A ledger name this version does not know | gonk lists a ledger named `x;y`, which is not shown: this version of ikigai-t3-adapter does not know such a name. | `tests/program.rs`, exact |
| `code set`: done, or done before | T3 shows the ledger `my_app` as APP from its next query on. | `tests/program.rs`, exact |
| `code set`: refused | `my-app` has the code MYAPP, and a code is never changed: an issue key such as MYAPP-12 may be written down somewhere. | `src/codes.rs` and `tests/program.rs`, exact |
| `code set`: gonk could not be asked | A sentence about gonk from the table above, gonk's own words after "gonk said:" if it gave any, and: No code was set, because one is given only to a ledger gonk lists. | none |
| `check`: gonk could not be asked | A sentence about gonk from the table above, and gonk's own words after "gonk said:" if it gave any | `tests/quic.rs`, in part |
| A codes file that cannot be used | The codes file, its path, "cannot be used", the reason, and: It was left as it is. Correct it or bring back a copy. Without it, a ledger may get another code than the one in T3's issue keys. | `tests/program.rs`, exact |
| A codes file that is a link to nothing | The codes file, its path, "is a link to a file that is not there", and: Nothing was written. Bring that file back, or remove the link to start without any codes. | `src/codes.rs`, exact |
| A new ledger whose code could not be written | `new` is not shown, because a new code must be written down first. The path, "could not be written", and the system's reason | `src/codes.rs` and `tests/program.rs`, exact |
| A codes file that could not be read just now, could not be written, or is being written | The codes file, its path, "could not be read just now", the system's reason, and: It was left as it is, so try again. | `src/codes.rs`, in part |
| A certificate file that is missing | There is no /home/robin/.config/ikigai/t3-adapter/gonk/client.crt, which this program needs to sign in to gonk. On gonk's machine, run `ikigai-gonk client add t3-adapter --ledger <ledger>=read` and restart gonk. Then copy the folder it made to /home/robin/.config/ikigai/t3-adapter/gonk. | `tests/quic.rs`, exact |
| A private key others can open | Other people on this machine can open the private key /home/robin/.config/ikigai/t3-adapter/gonk/client.key. Make it yours alone with `chmod 600`. | `tests/quic.rs`, exact |
| Certificates that do not fit together | The certificate in one folder cannot be used with gonk's in another file, and the reason | `tests/quic.rs`, exact except the reason |
| A new key, and what to do with it | This is the only time the key is shown. Paste it into T3's Linear key field. | `tests/program.rs`, in part |
| A setting that is refused | `t3-adapter.bind` is not a setting of this program, which reads t3-adapter.port, t3-adapter.viewer, t3-adapter.gonk, t3-adapter.gonk-page, t3-adapter.cert-dir, t3-adapter.server-cert and t3-adapter.claim-lease. It always listens on 127.0.0.1, and no setting changes that. | `tests/program.rs`, exact |
| A claim lease that cannot be read | `t3-adapter.claim-lease` must be a length of time in quotes from a minute to ten years, such as "7d" or "36h". | `a_claim_lasts_as_long_as_set`, in part |
| A command that is not known, with the usage text | `start` is not a command. Shows gonk ledgers in T3 Code's Issues panel, with comments and guarded state changes. | `tests/program.rs`, exact |
| A port that could not be opened | 127.0.0.1:1071 could not be opened, and the system's reason | `tests/program.rs`, in part |
| A setting written another way | `[t3-adapter]` is not written as this program reads its settings. Write each on a line of its own, such as `t3-adapter.port = 1071`. | `src/config.rs`, exact |
| A connection that could not be accepted | A connection could not be accepted, the system's reason, and: This is said once, until a minute passes without it. | `tests/program.rs`, exact except the reason |
| A system service that failed | The program could not start its threads, and the system's reason | none |
| Items gonk itself cannot read | gonk cannot read an item of `my-app`, so T3 is not shown it: and the item's name in gonk | `tests/program.rs`, exact |
| One of T3's operations in a new form, while it runs | T3 sent its operation `T3Viewer` in a form T3 Code v0.1.17 and v0.1.18 do not send. It is answered if it is valid, and refused with the reason if not. If T3 was updated, update this adapter too. Each new form is said once. | `tests/program.rs`, exact |
| A ledger with more labels than T3 reads | T3 reads at most 250 labels of `my-app`, which has more. | `tests/program.rs`, exact |
| Labels of one item left out because T3 reads 250 at most | T3 reads at most 250 labels of MYAPP-1, which has 251. | `tests/program.rs`, exact |
| Ledgers left out because T3 reads 250 at most | T3 reads at most 250 ledgers, so these are not shown: a, b. | `tests/program.rs`, exact |

What `scripts/t3-check` prints, on standard output, for whoever runs it or reads its job's log:

| Kind | Example | Test |
|---|---|---|
| The queries are the same | The queries of T3 Code v0.1.18 are the same as those of T3 Code v0.1.17. | `tests/t3_check.rs`, exact but the release |
| The queries differ, with the difference | The queries of T3 Code v0.1.19 differ from those of T3 Code v0.1.17, which this adapter answers. A query that changed may still be answered; one that is new is refused. The difference, with - for v0.1.17 and + for T3 Code v0.1.19: and the lines of `diff -u` | `tests/t3_check.rs`, in part |
| The setting is still read | T3 Code v0.1.18 still reads T3CODE_LINEAR_API_URL. | `tests/t3_check.rs`, exact but the release |
| The read of the setting is not found, outside comments | T3 Code v0.1.19 does not read T3CODE_LINEAR_API_URL in LinearApi.ts in the one way this script knows, Config.String("T3CODE_LINEAR_API_URL") outside a comment. If it no longer reads it, a T3 server of that release would send the adapter's key to Linear, and say "Linear rejected the API key". Do not use that release with the adapter until a person has read its LinearApi.ts. | `tests/t3_check.rs`, exact but the release, for a fixture without the name and one with it only in comments |
| It could not tell, on standard error | t3-check could not tell: https://raw.githubusercontent.com/pingdotgg/t3code/v9.9.9/packages/issue-tracker-linear/src/server/LinearApi.graphql could not be read. Or: https://github.com/pingdotgg/t3code/releases/latest redirects to no release tag. Each failed try of curl prints its own line before it. | none: it needs the network; run by hand for `--tag v9.9.9`, exit 2 |

T3's lines in the difference are printed without control characters other than tab and newline, so
an escape sequence in a release cannot move the cursor, retitle the terminal or color a job log.

The diff marks lines with `-` and `+`, which a screen reader reads as "dash" and "plus"; the sentence
before it says which is which.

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
| Refusals over HTTP are the exact sentences above | Pass | `cargo test --test door --test operations --test items`, for the rows marked exact |
| `scripts/t3-check` prints the sentences above | Pass | `cargo test --test t3_check` |
| `scripts/t3-check` prints T3's lines without control characters | Pass | `cargo test --test t3_check a_difference_carries_no_control_characters`, on `scripts/fixtures/escape` |
| Terminal text is the sentences above | Pass | `cargo test --lib --test program --test quic`, for the parts the table names |
| Outside text cannot send control characters to the terminal | Pass | the documentation test on `plain` in `src/text.rs`; `cargo test --test quic what_gonk_returns` for gonk's words |
| No meaning carried by color | Pass | the program emits no color or style codes: `grep -rn '\\x1b\|\\u{1b}' crates/*/src` finds only the example in `text.rs` that escapes one |
| Terminal text read by a screen reader | Blocked | no screen-reader session has been run |
| Sentences heard in T3 Code's panel with a screen reader | Blocked | T3 Code v0.1.17 was run against this program on 2026-12-26, without a screen reader |
| T3 Code used with the keyboard alone | Blocked | not tried |

**No screen reader has been used on any of this output.**

## Known limitations

- A sentence for a missing or wrong key, or for a caller taken for a web page, is replaced by T3's
  "Linear rejected the API key". The README says what that can mean and what to do.
- An author can be `urn:iki:host:gonk:client:` and 64 characters, for what was filed with a certificate
  and no author's name. A screen reader spells that out for each such item and comment. The
  item gonk sends has no other name for it.
- An item's state is a word as well as a color in T3. The six words are this program's, and T3 chooses
  how to show them.
- The certificate's fingerprint is 64 characters, which a screen reader spells out. It is the last
  thing in its sentence, so it can be skipped.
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

- 2026-12-29: the label warning reports when the ledger has more labels than T3 reads. A refused
  label query says "list the labels" without a filter suggestion. An invalid response names
  "gonk's list of labels" and the reason it cannot be read. See `tests/quic.rs`.

- 2026-12-24: first version, for the local door, the key and the first query.
- 2026-12-24: sentences for a full door, a key file that could not be read, values that nest or
  multiply, and settings written another way; three sentences that were missing.
- 2026-12-24: sentences for the connection to gonk, its certificate, the ledgers' codes, and the
  `check` and `code set` commands.
- 2026-12-24: sentences for a codes file that is lost, is a link to nothing or cannot be written, and
  for a gonk with a new certificate. What to do after a refusal names what shows a grant's ledgers.
- 2026-12-26: sentences for issue lists, issues, comments, labels, filters, search and paging, and for
  operations T3 does not send. The sentence that items cannot be shown yet is gone.
- 2026-12-26: a read gonk refuses is said by its kind: over budget, too busy, denied, not available,
  a connection lost, or another reason. gonk's own words are no longer shown in T3, and go to the log
  with the operation and the ledger.
- 2026-12-28: T3 Code v0.1.18 is named beside v0.1.17. Sentences for an operation T3 sends in a new
  form, the release named before the library's reason a query is not valid, and the words of
  `scripts/t3-check`.
- 2026-12-29: sentences for a comment written from T3: refused before it is sent, refused by gonk,
  refused for a grant to read with the README section that allows it, and sent with no answer, which
  may have been written. The refusal of every other change says that comments work. `check` says it
  cannot tell whether comments are allowed. The 413 sentence says a comment must fit in it.
- 2026-12-29, second round: sentences for close and reopen, their claim and dispatcher guards,
  grant and digest refusals, and writes whose outcome is unknown.
- 2026-12-30: sentences for claiming and releasing from T3: another person's claim named and
  refused, an item awaiting its dispatcher or closed, an assignee other than the viewer, a claim
  grant missing, gonk's refusals of an item that is not ready or is offered, and a claim that
  changed hands. Certificates are named `client` and 12 characters, or the viewer. The setting
  `t3-adapter.claim-lease`, and the refused-setting sentence that lists it.
- 2026-12-28, second round: `scripts/t3-check` looks for the read of the setting outside comments and
  says when it does not find the one it knows; T3's lines lose their control characters. The line for
  an operation in a new form says it is refused if it is not valid.

## References

- [WCAG 2.2](https://www.w3.org/TR/WCAG22/)
- [ikigai-cli's ACCESSIBILITY.md](https://github.com/ikigai-rs/ikigai-cli/blob/main/ACCESSIBILITY.md), the model this file follows
