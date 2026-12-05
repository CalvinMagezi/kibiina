#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| kibiina_fuzz::targets::run("segment_sealed", data));
