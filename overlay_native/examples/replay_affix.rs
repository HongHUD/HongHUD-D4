#![allow(dead_code)]
#[path="../src/build_data.rs"] mod build_data;
#[path="../src/affix_card.rs"] mod affix_card;
#[path="../src/affix.rs"] mod affix;
#[path="../src/native_ocr.rs"] mod native_ocr;
mod matcher {
    #[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
    pub struct RectI {pub x:i32,pub y:i32,pub w:i32,pub h:i32}
}
include!("../../research/native-spike/replay_body.rs");
fn main()->Result<(),Box<dyn std::error::Error>>{
    let args:Vec<_>=std::env::args().collect();
    if args.len()!=5 {return Err("usage: replay_affix <frame-dir> <selection.json> <result.json> <data-dir>".into());}
    replay(affix::AffixScanner::new(std::path::Path::new(&args[4]),false),&args)
}
