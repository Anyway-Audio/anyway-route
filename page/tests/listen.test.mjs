// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { listenSends } from "../page.mjs";

test("only the engine's own sends may be listened to, at the address of their origin and session", () => {
  const peer = {
    streamsSeen: [
      { name: "Stage", origin: "192.168.1.20", sessionId: 77, own: true },
      { name: "Booth", origin: "192.168.1.20", sessionId: 9007199254740993n, own: true },
      { name: "Other", origin: "192.168.1.30", sessionId: 5, own: false },
    ],
  };
  assert.deepEqual(listenSends(peer), [
    { name: "Booth", path: "/listen/192.168.1.20/9007199254740993" },
    { name: "Stage", path: "/listen/192.168.1.20/77" },
  ]);
  assert.deepEqual(listenSends(null), []);
  assert.deepEqual(listenSends({ streamsSeen: null }), []);
});
