#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| kibiina_fuzz::targets::run("app_key_change", data));
