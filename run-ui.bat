@echo off
setlocal
set "RUSTUP_HOME=D:\AI\DevTools\rust\rustup"
set "CARGO_HOME=D:\AI\DevTools\rust\cargo"
set "PATH=D:\AI\DevTools\rust\cargo\bin;%PATH%"
cd /d "F:\AI Work\LabelForge"
cargo run -p label-ui -- samples\product-label.json
