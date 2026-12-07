//! Which launch settings of a harness's [`HarnessConfig`] its adapter carries
//! out: an engine given one its adapter does not is refused when it is made.

use crate::api::*;

/// `Invalid`, naming the first launch setting a harness is given that its adapter does not carry out.
pub fn check(config: &HarnessesConfig) -> Result<()> {
    for harness in Harness::ALL {
        let given = config.get(harness);
        let refused = [
            (given.home.is_some() && harness != Harness::Codex, "a home of its own"),
            (!given.settings.is_empty() && harness != Harness::Codex, "launch settings"),
            (given.tools == ToolPolicy::ApplicationCatalog && harness != Harness::ClaudeCode, "the application catalog tool policy"),
            (given.agent.is_some() && harness != Harness::Antigravity, "an agent definition"),
        ];
        if let Some((_, setting)) = refused.into_iter().find(|(refused, _)| *refused) {
            return Err(EngineError::Invalid { message: format!("{} does not take {setting}.", harness.name()) });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(harness: Harness, config: HarnessConfig) -> Result<()> {
        check(&HarnessesConfig { each: [(harness, config)].into(), ..HarnessesConfig::default() })
    }

    #[test]
    fn each_harness_takes_the_launch_settings_its_adapter_carries_out_and_no_other() {
        let home = || HarnessConfig { home: Some("/scratch".into()), ..HarnessConfig::default() };
        let settings = || HarnessConfig { settings: vec!["model=x".into()], ..HarnessConfig::default() };
        let catalog = || HarnessConfig { tools: ToolPolicy::ApplicationCatalog, ..HarnessConfig::default() };
        let agent = || HarnessConfig { agent: Some("reviewer".into()), ..HarnessConfig::default() };
        assert_eq!(check(&HarnessesConfig::default()), Ok(()));
        for (harness, taken) in [(Harness::Codex, [home(), settings()]), (Harness::ClaudeCode, [catalog(), HarnessConfig::default()]), (Harness::Antigravity, [agent(), HarnessConfig::default()])] {
            for config in taken {
                assert_eq!(given(harness, config), Ok(()), "{harness:?}");
            }
        }
        let refused = |harness: Harness, config: HarnessConfig| given(harness, config).unwrap_err().to_string();
        assert_eq!(refused(Harness::ClaudeCode, home()), "Claude Code does not take a home of its own.");
        assert_eq!(refused(Harness::Antigravity, settings()), "Antigravity does not take launch settings.");
        assert_eq!(refused(Harness::Codex, catalog()), "Codex does not take the application catalog tool policy.");
        assert_eq!(refused(Harness::ClaudeCode, agent()), "Claude Code does not take an agent definition.");
    }
}
