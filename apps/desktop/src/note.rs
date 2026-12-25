// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `note!`.

/// Says something to whoever reads the program's output. `eprintln!` ends the program when that
/// cannot be written (a full disk, a closed pipe).
#[macro_export]
macro_rules! note {
    ($($words:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($words)*);
    }};
}
