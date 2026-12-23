//! G-513: the engine writes to one home from two threads, each with its own
//! `Profile`, and the command may run beside it. A record a person typed must
//! be saved, whatever else is being written at that moment.

use kibiina_node::Profile;

#[test]
fn records_added_from_two_profiles_at_once_are_all_saved() {
    let home = std::env::temp_dir().join(format!("kibiina-two-writers-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    Profile::open(&home, "farm phone")
        .unwrap()
        .init("farm")
        .unwrap();
    let writers: Vec<_> = (0..2)
        .map(|w| {
            let home = home.clone();
            std::thread::spawn(move || {
                let mut p = Profile::open(&home, "farm phone").unwrap();
                for n in 0..40 {
                    p.add("farm.note", &format!("writer {w} record {n}"))
                        .unwrap();
                }
            })
        })
        .collect();
    for w in writers {
        w.join().unwrap();
    }
    let p = Profile::open(&home, "farm phone").unwrap();
    assert_eq!(p.list().unwrap().len(), 80);
    // Windows cannot remove a file that is still open.
    drop(p);
    std::fs::remove_dir_all(&home).unwrap();
}
