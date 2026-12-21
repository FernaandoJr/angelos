use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    hint::black_box,
    io::{self, Write},
    time::{Duration, Instant},
};

fn measure(iterations: usize, mut run: impl FnMut()) -> Duration {
    run();
    let start = Instant::now();
    for _ in 0..iterations {
        run();
    }
    start.elapsed()
}

fn accounts(chats: &BTreeMap<usize, usize>, ready: &HashSet<usize>, profiles: usize) {
    let before = measure(500, || {
        for account in 0..profiles {
            black_box(
                black_box(chats)
                    .iter()
                    .any(|(id, candidate)| *candidate == account && black_box(ready).contains(id)),
            );
        }
    });
    let after = measure(500, || {
        let accounts: HashSet<_> = black_box(ready)
            .iter()
            .filter_map(|id| black_box(chats).get(id))
            .collect();
        for account in 0..profiles {
            black_box(accounts.contains(&account));
        }
    });
    println!(
        "Account lookup ({profiles} profiles, {} ready): {before:?} -> {after:?}",
        ready.len()
    );
}

fn old_border(row: &[char]) -> bool {
    let text: String = row.iter().copied().collect();
    let text = text.trim();
    text.starts_with('─') && text.chars().take(8).count() == 8 && text.chars().all(|ch| ch == '─')
}

fn new_border(chars: impl Iterator<Item = char>) -> bool {
    let mut chars = chars.skip_while(|ch| ch.is_whitespace());
    let mut rules = 0;
    for ch in chars.by_ref() {
        if ch != '─' {
            return rules >= 8 && ch.is_whitespace() && chars.all(char::is_whitespace);
        }
        rules += 1;
    }
    rules >= 8
}

fn prompt_borders() {
    let rows: Vec<Vec<char>> = (0..60)
        .map(|row| {
            let mut cells = vec![' '; 160];
            if [10, 50].contains(&row) {
                cells.fill('─');
            } else {
                cells[2] = 'x';
            }
            cells
        })
        .collect();
    for row in &rows {
        assert_eq!(old_border(row), new_border(row.iter().copied()));
    }
    let before = measure(10_000, || {
        for row in black_box(&rows) {
            black_box(old_border(row));
        }
    });
    let after = measure(10_000, || {
        for row in black_box(&rows) {
            black_box(new_border(row.iter().copied()));
        }
    });
    println!("Prompt border detection: {before:?} -> {after:?}");
}

fn diagnostics() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let before_path = dir.path().join("before.log");
    let after_path = dir.path().join("after.log");
    let record = serde_json::json!({
        "unix_ms": 123456, "pid": 1234, "version": "0.8.0", "trace": null, "event": "codex.protocol",
        "fields": {
            "method": "item/agentMessage/delta", "profile": "test-profile",
            "thread": "thread-id", "turn": "turn-id", "bytes": 256
        }
    });
    let mut old = OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(&before_path)?;
    let mut new = OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(&after_path)?;
    let before = measure(10_000, || writeln!(old, "{record}").unwrap());
    let after = measure(10_000, || {
        let mut line = record.to_string();
        line.push('\n');
        new.write_all(line.as_bytes()).unwrap();
    });
    drop((old, new));
    assert_eq!(fs::read(before_path)?, fs::read(after_path)?);
    println!("Diagnostic append: {before:?} -> {after:?}");
    Ok(())
}

fn main() -> io::Result<()> {
    let chats: BTreeMap<_, _> = (0..20_000).map(|id| (id, id % 64)).collect();
    let ready: HashSet<_> = (19_000..19_008).collect();
    for _ in 0..3 {
        accounts(&chats, &ready, 64);
        accounts(&chats, &HashSet::new(), 64);
        prompt_borders();
        diagnostics()?;
    }
    Ok(())
}
