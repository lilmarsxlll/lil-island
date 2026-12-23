//! Вшивает в `.exe` манифест: программе хватает прав обычного пользователя (`asInvoker`), поэтому
//! Windows запускает ее по двойному щелчку и не спрашивает права администратора. Туда же кладет иконку
//! и версию программы.

use std::env;

use embed_manifest::manifest::ExecutionLevel;
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    // `cfg!(windows)` здесь говорил бы о системе, на которой собирают.
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let manifest =
            new_manifest("lil-island").requested_execution_level(ExecutionLevel::AsInvoker);
        embed_manifest(manifest).expect("манифест не вшит");
        let result = winresource::WindowsResource::new()
            .set_icon("icons/icon.ico")
            .compile();
        match result {
            Ok(()) => {}
            // Для проверки кода из Linux mingw не нужен, поэтому без него сборка не падает.
            Err(error) if !cfg!(windows) => println!("cargo:warning=иконка не вшита: {error}"),
            Err(error) => panic!("иконка не вшита: {error}"),
        }
    }
}
