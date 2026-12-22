//! Вшивает в `.exe` манифест: программе хватает прав обычного пользователя (`asInvoker`), поэтому
//! Windows запускает ее по двойному щелчку и не спрашивает права администратора.

use std::env;

use embed_manifest::manifest::ExecutionLevel;
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // `cfg!(windows)` здесь говорил бы о системе, на которой собирают.
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let manifest =
            new_manifest("lil-island").requested_execution_level(ExecutionLevel::AsInvoker);
        embed_manifest(manifest).expect("манифест не вшит");
    }
}
