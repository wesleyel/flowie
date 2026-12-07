//! Fractional indexing keys, re-exported from [`midrank`].

pub use midrank::*;

#[cfg(all(test, feature = "store"))]
mod tests {
    use super::*;

    /// xorshift64*: a seeded generator, so failures replay.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    #[test]
    fn sqlite_binary_order_matches() {
        let mut rng = Rng(7);
        let mut keys: Vec<String> = Vec::new();
        for _ in 0..300 {
            let i = rng.below(keys.len() + 1);
            let key = between_with(i.checked_sub(1).map(|j| keys[j].as_str()), keys.get(i).map(String::as_str), rng.next());
            keys.insert(i, key);
        }
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE t (rank TEXT NOT NULL)").unwrap();
        let mut shuffled = keys.clone();
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, rng.below(i + 1));
        }
        for key in &shuffled {
            conn.execute("INSERT INTO t VALUES (?1)", [key]).unwrap();
        }
        let mut stmt = conn.prepare("SELECT rank FROM t ORDER BY rank").unwrap();
        let ordered: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(ordered, keys);
        let less: i64 = conn.query_row("SELECT ?1 < ?2", [&keys[0], &keys[1]], |r| r.get(0)).unwrap();
        assert_eq!(less, 1);
    }
}
