//! Print the code of each line of standard input as rows of 0 and 1, a blank
//! line after each. `check.py` reads this.

use std::io::BufRead;

fn main() {
    for line in std::io::stdin().lock().lines() {
        let Ok(text) = line else { break };
        match kibiina_qr::encode(&text) {
            Some(q) => println!("{}\n", q.rows().join("\n")),
            None => println!("too long\n"),
        }
    }
}
