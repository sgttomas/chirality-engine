//! Exercise both a desktop application's registry and the two-command test application.
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use chirality_engine::*;
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri::WebviewWindowBuilder;
use tauri_utils::acl::capability::Capability;
use tauri_utils::acl::manifest::{Manifest, PermissionFile};
use tauri_utils::acl::resolved::Resolved;

#[path = "../../../core/src/api/operations.rs"]
mod operations;
mod commands;
#[path = "../webview/mod.rs"]
mod webview;

/// The IPC API on cb9d0d9 is the public, unconditional methods in engine.rs
/// except host shutdown and event subscription. Discover them independently.
#[test]
fn declaration_covers_the_callable_engine_api() {
    let source = syn::parse_file(include_str!("../../../core/src/engine.rs")).unwrap();
    let mut api = BTreeSet::new();
    for item in source.items {
        let syn::Item::Impl(block) = item else { continue };
        if !matches!(&*block.self_ty, syn::Type::Path(ty) if ty.path.is_ident("Engine")) {
            continue;
        }
        for item in block.items {
            let syn::ImplItem::Fn(method) = item else { continue };
            if matches!(method.vis, syn::Visibility::Public(_)) && !method.attrs.iter().any(|a| a.path().is_ident("cfg")) {
                api.insert(method.sig.ident.to_string());
            }
        }
    }
    assert!(api.remove("shutdown") && api.remove("subscribe"));
    assert!(api.contains("try_start_turn") && api.len() >= 28);
    let declared: Vec<_> = operations::declaration().iter().map(|op| op.name).collect();
    assert_eq!(declared.iter().map(|name| name.to_string()).collect::<BTreeSet<_>>(), api);
    assert_eq!(declared, crate::COMMANDS);
}

#[test]
fn generated_ipc_matches_fresh_bindings() {
    let input = serde_json::to_string(&(operations::declaration(), operations::trial())).unwrap();
    let check = Command::new("node").args(["../../packages/ui/scripts/bindings-index.mjs", "--check", &input]).status().unwrap();
    assert!(check.success(), "regenerate with npm run bindings");
}

#[test]
fn synthetic_command_requires_the_generated_grant() {
    let trial: Vec<_> = operations::trial().iter().map(|op| op.name).collect();
    assert_eq!(trial, commands::COMMANDS);
    assert!(!crate::COMMANDS.contains(&"probe_project"));
    for granted in [true, false] {
        let root = std::env::temp_dir().join(format!("ipc-trial-{}-{granted}", std::process::id()));
        let project = root.join("test-project");
        std::fs::create_dir_all(&project).unwrap();
        let project = project.canonicalize().unwrap();
        let files: PermissionFile = toml::from_str(include_str!("engine.toml")).unwrap();
        let acl = BTreeMap::from([(tauri_utils::acl::APP_ACL_KEY.to_owned(), Manifest::new(vec![files], None))]);
        let mut capability: Capability = toml::from_str("identifier = \"main\"\nwindows = [\"main\"]\npermissions = [\"allow-engine\"]").unwrap();
        if !granted {
            capability.permissions.clear();
        }
        let resolved = Resolved::resolve(&acl, BTreeMap::from([("main".into(), capability)]), tauri_utils::platform::Target::current()).unwrap();
        assert!(resolved.has_app_acl);
        let mut context = mock_context(noop_assets());
        *context.runtime_authority_mut() = tauri::runtime_authority!(acl, resolved);
        let config = EngineConfig {
            harnesses: HarnessesConfig { managed_dir: Some(root.join("managed")), ..Default::default() },
            state_dir: root.join("state"),
            workflow_roots: vec![],
            tools: None,
            external: vec![],
        };
        let app = mock_builder().plugin(crate::plugin(move |_| Ok(config))).invoke_handler(commands::handle).build(context).unwrap();
        let window = WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
        let mut client = webview::Client::new(&project, if granted { "granted" } else { "denied" });
        let response = client.invoke::<Project>(&window, "engine:probe_project");
        if granted {
            assert_eq!(response.unwrap().path, project);
        } else {
            let error = response.unwrap_err();
            assert!(error.to_string().contains("not allowed"), "{error}");
        }
        client.finish();
        tauri::async_runtime::block_on(crate::shutdown(app.handle()));
        std::fs::remove_dir_all(root).unwrap();
    }
}
