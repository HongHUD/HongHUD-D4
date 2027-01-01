use super::command::{Command, Library, OfferChoice, ShelfAction};
use crate::{diagnostics_settings as settings, world_boss};
use serde_json::json;

#[test]
fn stale_or_malformed_commands_never_fall_through_to_selection() {
    for raw in [
        r#"{"variant":1,"build_key":7}"#,
        r#"{"variant":0,"build_key":8,"linkHero":3}"#,
        r#"{"variant":0,"build_key":8,"linkHero":null}"#,
        r#"{"variant":0,"build_key":8,"targetCard":3}"#,
        r#"{"variant":0,"build_key":8,"import":"ignored"}"#,
        r#"{"guide":"A","action":"open","build_key":7}"#,
        r#"{"guide":"A","action":"open","build_key":null}"#,
        r#"{"guide":"A","action":"move","on":true}"#,
        r#"{"core_affix":"demo","bd":"ab","checked":true,"build_key":7}"#,
        r#"{"refresh":true,"build_key":7}"#,
        r#"{"restore":true,"build_key":7}"#,
        r#"{"restore":true}"#,
        r#"{"variant":1}"#,
        r#"{"variant":-1,"build_key":8}"#,
        r#"{"usage_tab":"gear","build_key":7}"#,
        r#"{"usage_tab":"other","build_key":8}"#,
        r#"{"usage_tab":"gear","build_key":8,"name":"x"}"#,
        r#"{"update":"other"}"#,
        r#"{"update":"install"}"#,
        r#"{"update":"rollback","version":"v1.2.3"}"#,
        r#"{"update":"pin","fixed":1}"#,
        r#"{"boss":"other"}"#,
        r#"{"ready":true,"cancel_import":true}"#,
        r#"{"guide":"A","action":"open","variant":0}"#,
        r#"{"guide":"A","action":"star","on":true,"restore":true}"#,
        r#"{"variant":0,"variant":1,"build_key":8}"#,
        r#"[true]"#,
        r#"[0,8]"#,
    ] {
        assert!(Command::parse(raw, 8).is_none(), "{raw}");
    }
}

#[test]
fn valid_commands_cover_every_webview_action() {
    for raw in [
        r#"{"ready":true}"#,
        r#"{"guideSite":"https://example.org/"}"#,
        r#"{"gameLanguage":"zhCN"}"#,
        r#"{"gameLanguage":"enUS"}"#,
        r#"{"open_scene_reports":true}"#,
        r#"{"open_log_directory":true}"#,
        r#"{"quality_sharing":true}"#,
        r#"{"quality_sharing":false}"#,
        r#"{"open_privacy":true}"#,
        r#"{"usage_tab":"boards","build_key":8}"#,
        r#"{"update":"check"}"#,
        r#"{"update":"pin","fixed":true}"#,
        r#"{"update":"install","version":"v1.2.3"}"#,
        r#"{"update":"rollback","version":"v1.2.2","data":false}"#,
        r#"{"guide":"A","action":"star","on":true,"build_key":8}"#,
        r#"{"guide":"A","action":"version","stamp":1}"#,
        r#"{"guide":"A","action":"history"}"#,
        r#"{"guide":"A","action":"source"}"#,
        r#"{"guide":"A","action":"article"}"#,
        r#"{"guide":"A","action":"note","text":"ok"}"#,
        r#"{"guide":"A","action":"undo"}"#,
        r#"{"guide":"A","action":"forget","build_key":8}"#,
        r#"{"guide":"A","action":"move","on":true,"after":true,"anchor":"B","build_key":8}"#,
        r#"{"refresh":true,"build_key":8}"#,
        r#"{"restore":true,"build_key":8}"#,
        r#"{"paste_guide":true}"#,
        r#"{"cancel_import":true}"#,
        r#"{"import":"A","online":true,"articleUrl":"https://example.org/"}"#,
        r#"{"offer_ticket":2,"choose_index":1,"favorite_only":true}"#,
        r#"{"offer_ticket":3,"choose_index":0,"save_update":true}"#,
        r#"{"core_affix":"力量","bd":"Ab","checked":true,"build_key":8}"#,
        r#"{"targetCard":1,"index":0,"variant":0,"grade":"rare","art":"","rows":[]}"#,
    ] {
        assert!(Command::parse(raw, 8).is_some(), "{raw}");
    }
}

#[test]
fn panel_variants_and_library_actions_keep_the_wire_format() {
    let parse = |raw| Command::parse(raw, 8).unwrap();
    assert!(matches!(
        parse(r#"{"variant":0,"build_key":8}"#),
        Command::Variant { variant: 0, .. }
    ));
    assert!(matches!(
        parse(r#"{"boss":"preview"}"#),
        Command::Boss {
            boss: world_boss::Command::Preview
        }
    ));
    assert!(matches!(
        parse(r#"{"boss":{"lead":1,"sound":true,"pinned":true}}"#),
        Command::Boss {
            boss: world_boss::Command::Save(_)
        }
    ));
    assert!(matches!(
        parse(r#"{"import":"A"}"#),
        Command::Import { online: false, .. }
    ));
    assert!(
        matches!(parse(r#"{"guide":"Ab","action":"open"}"#),Command::Library(Library{guide,action:ShelfAction::Open{},..}) if guide=="Ab")
    );
    assert!(matches!(
        parse(
            r#"{"guide":"aB","action":"move","on":true,"anchor":null,"after":false,"build_key":8}"#
        ),
        Command::Library(Library {
            action: ShelfAction::Move { anchor: None, .. },
            ..
        })
    ));
    assert!(matches!(
        parse(r#"{"offer_ticket":3}"#),
        Command::Offer(OfferChoice {
            choose_index: None,
            ..
        })
    ));
}

#[test]
fn preference_names_round_trip_to_the_shared_settings_contract() {
    for (key, v) in [
        (settings::SNAPSHOT_KEY, json!(11)),
        (settings::BOSS_PLAY_KEY, json!(true)),
        (settings::MINI_KEY, json!(false)),
        (settings::WORLD_KEY, json!(true)),
        (settings::ENABLED_KEY, json!(true)),
        (settings::QUALITY_KEY, json!(false)),
        (settings::DETAILS_KEY, json!(false)),
        (settings::MAX_MB_KEY, json!(5)),
    ] {
        let input = json!({(key):v});
        let Some(Command::Preference(change)) = Command::parse(&input.to_string(), 0) else {
            panic!("{input}")
        };
        assert_eq!(json!(change), input);
    }
}

#[test]
#[ignore = "requires WebView2 and D4_PANEL_SESSION with two equipped variants"]
fn offline_library_and_variant_commands_round_trip() -> crate::Result<()> {
    use super::PanelHost;
    use crate::{
        build_cache, panel_art, panel_document, selection_tests::TestHome, ui, Action, Diagnostics,
    };
    use serde_json::Value;
    use std::{
        fs,
        time::{Duration, Instant},
    };
    use tao::{
        event::Event,
        event_loop::{ControlFlow, EventLoopBuilder},
        platform::{run_return::EventLoopExtRunReturn, windows::EventLoopBuilderExtWindows},
        window::WindowBuilder,
    };
    use wry::{WebContext, WebViewBuilder};

    let home = TestHome::new();
    let snapshot: Value = serde_json::from_slice(&fs::read(
        std::env::var_os("D4_PANEL_SESSION").ok_or("missing export")?,
    )?)?;
    let build = &snapshot["build"];
    let variants = build["variants"].as_array().ok_or("missing variants")?;
    let plans: Vec<_> = variants
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let n = v["gearAffixes"].as_array()?.len();
            (1..=32).contains(&n).then_some((i, n))
        })
        .take(2)
        .collect();
    assert_eq!(plans.len(), 2);
    build_cache::remember(&home.0, build, plans[0].0)?;
    let mut events = EventLoopBuilder::<Action>::with_user_event()
        .with_any_thread(true)
        .build();
    let window = WindowBuilder::new().with_visible(false).build(&events)?;
    let verification = WindowBuilder::new().with_visible(false).build(&events)?;
    let mut context = WebContext::new(Some(home.0.join("webview")));
    let tx = events.create_proxy();
    let panel = WebViewBuilder::new_with_web_context(&mut context)
        .with_custom_protocol("hudart".into(), |_, request| {
            panel_art::image(request.uri().path())
        })
        .with_html(panel_document())
        .with_ipc_handler(move |r| {
            let _ = tx.send_event(Action::Panel(r.body().clone()));
        })
        .build(&window)?;
    let diagnostics = Diagnostics::new(&home.0, &home.0, None);
    let mut host = PanelHost::new(
        super::Views { panel, context, verification, proxy: events.create_proxy() },
        home.engine(),
        diagnostics,
        world_boss::Timer::new(&home.0),
        Ok(None),
    );
    let mut stage = 0;
    let deadline = Instant::now() + Duration::from_secs(30);
    events.run_return(|event,_,flow| {
        if let Event::UserEvent(Action::Panel(raw))=event {
            let wire:Value=serde_json::from_str(&raw).unwrap();
            if wire["ready"]==true {
                // No online updater, live player profile or overlay process.
                let command = format!(r#"{{"guide":{},"action":"open","build_key":0}}"#,build["bd"]);
                host.dispatch(&command);
                assert_eq!(host.engine.revision, 0, "a command overtook startup");
                assert!(matches!(host.restoring.take(), Some(Ok(None))));
                ui(&host.panel,panel_art::CATALOGS);
                ui(&host.panel,&format!("send({{guide:{},action:'open',build_key:0}})",build["bd"]));
            } else {
                host.dispatch(&raw);
                let (variant,n) = plans[stage];
                if wire["targetCard"] == stage+1 && wire["index"] == n-1 {
                    assert_eq!(host.engine.revision, (stage+1) as u64);
                    assert_eq!(host.engine.saved_variant,Some(variant));
                    for index in 0..n {
                        let path=host.engine.session.join(format!("target-{index}.card"));
                        let card:Value=serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                        assert_eq!(card["revision"],stage+1);
                        assert_eq!(card["variant"],variant);
                        assert_eq!(card["slot"],variants[variant]["gearAffixes"][index]["slot"]);
                    }
                    stage+=1;
                    if stage==1 {
                        // Old guide key is now stale, even for a valid variant.
                        ui(&host.panel,&format!("send({{variant:{0},build_key:0}});$('variants').value='{0}';$('variants').dispatchEvent(new Event('change'))",plans[1].0));
                    }
                }
            }
        }
        *flow=if stage==2 || Instant::now()>=deadline {ControlFlow::Exit} else {ControlFlow::WaitUntil(deadline)};
    });
    assert_eq!(stage, 2);
    assert_eq!(build_cache::startup(&home.0).unwrap().1, plans[1].0);
    crate::target_card::clear(&host.engine.session);
    Ok(())
}
