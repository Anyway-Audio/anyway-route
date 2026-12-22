// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// The page's WebAssembly module, loaded for node's tests, and given to page.mjs (useCore). PAGE
// names the directory it was built into (default: the one built into the program).

import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { useCore } from "../page.mjs";

const dir = resolve(process.env.PAGE ?? "tools/anyway-route-cli/page");
export const glue = await import(pathToFileURL(join(dir, "anyway_control_web.js")).href);
glue.initSync({ module: readFileSync(join(dir, "anyway_control_web_bg.wasm")) });
useCore(glue);
