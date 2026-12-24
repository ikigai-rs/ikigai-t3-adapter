# Changelog

Every change a person running this program would notice goes here, newest first, under the release
that carries it.

## Unreleased

- `serve` answers T3 Code `v0.1.17` on `127.0.0.1`. It checks the host name, refuses web pages,
  and needs the key. It cannot connect to gonk yet, and says so in T3.
- `key new` makes the key T3 sends, prints it once and keeps only its SHA-256 and its expiry, 90
  days on. An expired key is answered with a sentence that says how to replace it.
- It serves 64 connections at once and says when it is full. It refuses a query whose fragments or
  variables make it nest too deep or grow too large.
- A `t3-adapter` setting that is unknown, or written as a table or with quotes, stops the start.
- Every change T3 asks for is refused with a sentence: ledgers are read-only through T3.
