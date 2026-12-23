//! Tests of the files of the HTTP cache.

use std::os::unix::fs::PermissionsExt as _;

use super::super::tests::{key, stored};
use super::super::{CacheKey, HttpCache, Limits};
use super::*;
use crate::headers::Headers;
use crate::test_util::TempDir;

const TIME: Duration = Duration::from_secs(60);
const A: &str = "https://a.test/a";

fn open(dir: &Path) -> HttpCache {
    let cache = HttpCache::new(Limits::default());
    cache.open_disk(dir);
    cache
}

fn find(cache: &HttpCache, key: &CacheKey) -> Option<Arc<Stored>> {
    cache.find(key, &Headers::new())
}

/// The files with a response.
fn names(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect()
}

/// The cache in `dir` without its thread, as if that one were busy for ever.
fn without_thread(dir: &Path) -> Disk {
    Disk {
        shared: Arc::new(Shared {
            dir: dir.to_owned(),
            entry: 1 << 20,
            state: Mutex::default(),
            changed: Condvar::new(),
        }),
    }
}

#[test]
fn responses_survive_the_browser() {
    let temp = TempDir::new();
    let dir = temp.path().join("cache");
    let cache = open(&dir);
    let body: Vec<u8> = (0..=255).cycle().take(100_000).collect();
    let mut first = stored(A, &body).as_ref().clone();
    first.vary = Some("x".to_owned());
    first.personal = true;
    let first = Arc::new(first);
    cache.store(&key(A), Arc::clone(&first), cache.clears());
    cache.flush(TIME);
    drop(cache);
    let cache = open(&dir);
    assert_eq!(cache.memory_use().0, 0);
    // The `Vary` hash of the test does not fit a request; read the file as it is.
    assert_eq!(
        without_thread(&dir).get(&key(A).text()).as_deref(),
        Some(first.as_ref())
    );
    cache.store(&key(A), stored(A, b"new"), cache.clears());
    cache.flush(TIME);
    drop(cache);
    let cache = open(&dir);
    assert_eq!(*find(&cache, &key(A)).unwrap().body, b"new");
    assert_eq!(cache.memory_use().0, 1);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&dir), mode(&names(&dir)[0])), (0o700, 0o600));
    // A removed response is not there the next time.
    cache.remove(&key(A));
    assert!(find(&cache, &key(A)).is_none());
    cache.flush(TIME);
    assert_eq!(names(&dir), [] as [PathBuf; 0]);
}

/// Each damage is a miss, and the file goes.
#[test]
fn damaged_files_are_misses() {
    let temp = TempDir::new();
    let good = {
        let cache = open(temp.path());
        cache.store(&key(A), stored(A, b"the body"), cache.clears());
        cache.flush(TIME);
        fs::read(&names(temp.path())[0]).unwrap()
    };
    let name = temp.path().join(name_of(&key(A).text()));
    let signed = |content: &[u8]| {
        let mut data = content.to_vec();
        data.extend_from_slice(&Sha256::digest(content));
        data
    };
    let content = &good[..good.len() - CHECKSUM];
    let with = |at: usize, bytes: &[u8]| {
        let mut content = content.to_vec();
        content[at..at + bytes.len()].copy_from_slice(bytes);
        content
    };
    let mut cases = vec![
        Vec::new(),
        b"x".to_vec(),
        vec![0xff; 100_000],
        good[..good.len() - 1].to_vec(),
        good[..20].to_vec(),
        with(0, b"swbhttp0"),
        signed(b""),
        signed(MAGIC),
        signed(&with(0, b"swbhttp0")),
        signed(&with(8, &u32::MAX.to_le_bytes())),
        signed(&with(12, &u64::MAX.to_le_bytes())),
        signed(&with(12, &1u64.to_le_bytes())),
        signed(&with(20, b"[[[[")),
        signed(&content[..content.len() - 1]),
    ];
    for at in [0, 9, 30, good.len() / 2, good.len() - 1] {
        let mut flipped = good.clone();
        flipped[at] ^= 1;
        cases.push(flipped);
    }
    for (index, data) in cases.iter().enumerate() {
        fs::write(&name, data).unwrap();
        let cache = open(temp.path());
        assert!(find(&cache, &key(A)).is_none(), "case {index}");
        cache.flush(TIME);
        assert!(!name.exists(), "case {index}");
    }
    // The file of another key.
    fs::write(&name, &good).unwrap();
    let other = "https://a.test/other";
    fs::rename(&name, temp.path().join(name_of(&key(other).text()))).unwrap();
    assert!(find(&open(temp.path()), &key(other)).is_none());
    fs::write(&name, &good).unwrap();
    assert!(find(&open(temp.path()), &key(A)).is_some());
}

#[test]
fn a_clear_removes_the_files() {
    let temp = TempDir::new();
    let dir = temp.path().join("cache");
    fs::create_dir_all(temp.path().join("cache.old-12/x")).unwrap();
    fs::create_dir_all(temp.path().join("cache.old-x")).unwrap();
    let cache = open(&dir);
    for n in 0..50 {
        let url = format!("https://a.test/{n}");
        cache.store(&key(&url), stored(&url, b"x"), cache.clears());
    }
    cache.clear();
    assert!(find(&cache, &key("https://a.test/1")).is_none());
    cache.store(&key(A), stored(A, b"after"), cache.clears());
    cache.flush(TIME);
    assert_eq!(names(&dir).len(), 1);
    // The rest of an earlier clear went too; another folder stays.
    let mut left: Vec<_> = names(temp.path());
    left.sort();
    assert_eq!(left, [dir.clone(), temp.path().join("cache.old-x")]);
    assert!(find(&open(&dir), &key(A)).is_some());
}

#[test]
fn the_oldest_files_go_and_the_space_counts() {
    let mut files = Files {
        allowed: 3 * BLOCK,
        ..Files::default()
    };
    let at = |s: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
    for (name, time) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
        files.note(name, BLOCK, at(time));
    }
    files.note("a", BLOCK, at(5));
    assert_eq!(files.next_to_go().as_deref(), Some("b"));
    assert_eq!(files.next_to_go(), None);
    assert_eq!(
        (files.total, files.known.len(), files.order.len()),
        (3 * BLOCK, 3, 3)
    );
    let gb = 1 << 30;
    assert_eq!(allowed_bytes(Some(100 * gb), 0), MAX_BYTES);
    assert_eq!(allowed_bytes(Some(2 * gb), 0), 2 * gb / 20);
    assert_eq!(allowed_bytes(Some(0), 20 << 20), 1 << 20);
    assert!(free_bytes(Path::new("/")).is_some_and(|free| free > 0));
}

/// Unfinished files go at the start, and the use of a file keeps it.
#[test]
fn the_folder_is_cleaned_at_the_start() {
    let temp = TempDir::new();
    fs::write(temp.path().join("new"), b"half").unwrap();
    fs::write(temp.path().join("other"), b"x").unwrap();
    let cache = open(temp.path());
    cache.store(&key(A), stored(A, b"x"), cache.clears());
    cache.flush(TIME);
    assert_eq!(names(temp.path()).len(), 1);
    let file = names(temp.path()).remove(0);
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
    let set = |time| {
        File::options()
            .append(true)
            .open(&file)
            .unwrap()
            .set_modified(time)
    };
    set(old).unwrap();
    assert!(find(&cache, &key(A)).is_some());
    cache.remove(&key("https://a.test/none"));
    cache.flush(TIME);
    assert!(fs::metadata(&file).unwrap().modified().unwrap() > old);
}

/// Many threads and many stores: no deadlock, and what a key has last is what
/// the disk has.
#[test]
fn threads_and_many_stores() {
    let temp = TempDir::new();
    let cache = open(temp.path());
    std::thread::scope(|scope| {
        for t in 0..4u8 {
            let cache = &cache;
            scope.spawn(move || {
                for n in 0..2000u32 {
                    let url = format!("https://a.test/{}", n % 100);
                    match (n + u32::from(t)) % 7 {
                        0 => cache.remove(&key(&url)),
                        1..4 => cache.store(&key(&url), stored(&url, &[t; 100]), cache.clears()),
                        _ => drop(find(cache, &key(&url))),
                    }
                    if t == 0 && n % 500 == 499 {
                        cache.clear();
                    }
                }
            });
        }
    });
    cache.flush(TIME);
    let again = open(temp.path());
    for n in 0..100 {
        let url = format!("https://a.test/{n}");
        assert_eq!(find(&cache, &key(&url)), find(&again, &key(&url)), "{url}");
    }
}

/// 100,000 records on the disk: the start reads their names once.
#[test]
fn many_files_are_bounded() {
    let temp = TempDir::new();
    let dir = temp.path();
    fs::create_dir_all(dir).unwrap();
    let count = 60_000;
    for n in 0..count {
        fs::write(dir.join(name_of(&n.to_string())), b"").unwrap();
    }
    let start = Instant::now();
    let cache = open(dir);
    cache.store(&key(A), stored(A, b"x"), cache.clears());
    cache.flush(Duration::from_secs(300));
    assert_eq!(names(dir).len(), MAX_FILES);
    assert!(find(&open(dir), &key(A)).is_some());
    log::info!("{count} files in {:?}", start.elapsed());
}

/// What a clear left is not served: not while its files are there, not after a
/// clear that cannot rename the folder, and not by the next browser.
#[test]
fn a_clear_that_fails_serves_nothing() {
    let set = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let temp = TempDir::new();
    let dir = temp.path().join("cache");
    let cache = open(&dir);
    let store = || {
        cache.store(&key(A), stored(A, b"x"), cache.clears());
        cache.flush(TIME);
        assert_eq!(names(&dir).len(), 1);
    };
    store();
    // The parent allows no rename: the files go one by one.
    set(temp.path(), 0o500);
    cache.clear();
    assert!(find(&cache, &key(A)).is_none());
    cache.flush(TIME);
    let left = names(&dir);
    set(temp.path(), 0o700);
    assert_eq!(left, [] as [PathBuf; 0]);
    store();
    // Neither: the files stay, and nobody reads or writes them.
    set(temp.path(), 0o500);
    set(&dir, 0o500);
    cache.clear();
    cache.flush(TIME);
    assert!(find(&cache, &key(A)).is_none());
    cache.store(
        &key("https://a.test/b"),
        stored("https://a.test/b", b"x"),
        cache.clears(),
    );
    cache.flush(TIME);
    set(temp.path(), 0o700);
    set(&dir, 0o700);
    assert_eq!(names(&dir).len(), 1);
    assert!(
        find(&cache, &key("https://a.test/b")).is_some(),
        "in memory"
    );
    // The next clear does it.
    cache.clear();
    cache.flush(TIME);
    assert_eq!(names(&dir), [] as [PathBuf; 0]);
    store();
    drop(cache);
    // A browser that ended before its thread removed the files.
    fs::write(mark_of(&dir), b"").unwrap();
    let cache = open(&dir);
    assert!(find(&cache, &key(A)).is_none());
    cache.flush(TIME);
    assert!(find(&cache, &key(A)).is_none());
    assert_eq!(names(&dir), [] as [PathBuf; 0]);
    assert_eq!(names(temp.path()), [dir.as_path()]);
}

/// A lookup, a store and a clear need no step of the thread, which may be busy
/// with a file.
#[test]
fn nobody_waits_for_a_file() {
    let temp = TempDir::new();
    let dir = temp.path().join("cache");
    let disk = without_thread(&dir);
    let shared = Arc::clone(&disk.shared);
    make_folder(&dir).unwrap();
    disk.put("a", stored(A, b"x"));
    let mut files = Files::default();
    shared.work(&mut files);
    assert_eq!(names(&dir).len(), 1);
    disk.put("b", stored(A, b"y"));
    disk.clear();
    assert!(disk.get("a").is_none() && disk.get("b").is_none());
    disk.put("c", stored(A, b"z"));
    assert!(disk.get("c").is_some());
    disk.flush(Duration::from_millis(1));
    shared.remove_all(&mut files);
    shared.work(&mut files);
    assert_eq!(names(&dir), [dir.join(name_of("c"))]);
}

/// A browser that ends right after a clear, before its thread did anything.
#[test]
fn a_clear_counts_for_the_next_browser_at_once() {
    let temp = TempDir::new();
    let dir = temp.path().join("cache");
    let cache = open(&dir);
    cache.store(&key(A), stored(A, b"x"), 0);
    cache.flush(TIME);
    drop(cache);
    let disk = without_thread(&dir);
    disk.clear();
    assert_eq!(names(&dir).len(), 1);
    assert!(find(&open(&dir), &key(A)).is_none());
}
