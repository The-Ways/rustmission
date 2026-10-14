# rustmission

A lightweight desktop remote for [Transmission](https://transmissionbt.com). It covers the Transmission features of [Electorrent](https://github.com/tympanix/Electorrent) and talks only to Transmission.

The app is a native Rust program with a [Dioxus 0.7](https://dioxuslabs.com/learn/0.7/tutorial/) UI. The window uses the operating-system webview. It does not ship Chromium, Node, or Electron.

## For the implementing agent

Read [`SPEC.md`](SPEC.md) first, then the documents it lists, in order. Implement the milestones in [`docs/milestones.md`](docs/milestones.md). Do not start from Electorrent’s TypeScript and translate it file by file. Match the behavior described here.

Protocol reference: the [Transmission RPC specification](https://github.com/transmission/transmission/blob/main/docs/rpc-spec.md).

Electorrent source used to write this spec lives in the sibling `Electorrent/` directory of the workspace that produced these documents. Treat that tree as a behavior reference for Transmission only.
