//! The language is sequential: `p; q` in one input means `p` and then `q`, each
//! in an input of its own.
#![cfg(any(feature = "wasmtime", feature = "swasm"))]

#[path = "../../tests/common/mod.rs"]
mod common;

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;

use common::Engine;
use toy::generate::{List, Random};
use toy::repl::Toy;

on_each_runtime! {
    an_input_means_its_phrases_one_after_the_other
}

const LISTS: u64 = 200;

/// What the inputs show in a new session.
fn output<E: Engine>(inputs: &[String]) -> String {
    let (runtime, output) = E::with_output();
    let mut toy = Toy::new(runtime).expect("the runtime runs");
    for input in inputs {
        if let Err(failure) = toy.input(input) {
            panic!("{failure}, in `{input}`");
        }
    }
    output.text()
}

fn assert_same<E: Engine>(seed: u64, inputs: &[String], expected: &str) {
    let shown = output::<E>(inputs);
    if shown != expected {
        let line = shown
            .lines()
            .zip(expected.lines())
            .position(|(a, b)| a != b);
        panic!(
            "seed {seed}, line {line:?}\n{}\nshowed\n{shown}\nand not\n{expected}",
            inputs.join("\n")
        );
    }
}

fn an_input_means_its_phrases_one_after_the_other<E: Engine>() {
    let next = AtomicU64::new(0);
    let (lists, kept, seen) = (
        AtomicUsize::new(0),
        AtomicUsize::new(0),
        AtomicUsize::new(0),
    );
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(1, NonZeroUsize::get) {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= LISTS {
                        return;
                    }
                    let Some(list) = List::new(seed) else {
                        continue;
                    };
                    assert_same::<E>(seed, &[list.whole()], &list.output);
                    let cut = list.cut(&mut Random::new(seed));
                    assert_same::<E>(seed, &cut, &list.output);
                    lists.fetch_add(1, Ordering::Relaxed);
                    kept.fetch_add((list.old_kept > 0).into(), Ordering::Relaxed);
                    seen.fetch_add((list.new_seen > 0).into(), Ordering::Relaxed);
                }
            });
        }
    });
    let (lists, kept, seen) = (lists.into_inner(), kept.into_inner(), seen.into_inner());
    println!("{lists} lists, {kept} use an old definition, {seen} see a new one");
    // Without these the test passes with the linking wrong.
    assert!(lists as u64 > LISTS * 9 / 10, "{lists} lists ran");
    assert!(kept > lists / 3, "{kept} of {lists} use an old definition");
    assert!(seen > lists / 3, "{seen} of {lists} see a new one");
}
