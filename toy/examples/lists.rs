//! Writes the lists of phrases of the test that the language is sequential, for
//! the tests that run in Deno: a JSON array of `{ inputs, output }`, where each
//! list is there as one input and cut into many.

use toy::generate::{List, Random};

fn main() {
    let mut lists = Vec::new();
    for seed in 0..100 {
        let Some(list) = List::new(seed) else {
            continue;
        };
        for inputs in [vec![list.whole()], list.cut(&mut Random::new(seed))] {
            // The texts have only ASCII and `\n`, which Rust writes as JSON
            // does.
            lists.push(format!(
                "{{\"inputs\": {inputs:?}, \"output\": {:?}}}",
                list.output
            ));
        }
    }
    println!("[{}]", lists.join(",\n"));
}
