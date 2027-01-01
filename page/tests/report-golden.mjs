// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2027 Chase Fiore

// Writes "expected" into report-golden.json from page/report.mjs: node page/tests/report-golden.mjs
// The page's test and crates/anyway-route-app's read the same file, so the two stay alike.

import { readFileSync, writeFileSync } from "node:fs";
import { makeFile } from "../report.mjs";

const at = new URL("report-golden.json", import.meta.url);
const golden = JSON.parse(readFileSync(at, "utf8"));
golden.expected = makeFile(golden.answers, golden.made);
writeFileSync(at, `${JSON.stringify(golden, null, 2)}\n`);
