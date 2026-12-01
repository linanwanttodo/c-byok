//! Turn-scoped material: selected context and glob attachment.
use crate::{cursor::prompting::neutralize_prompt_body, cursor::protocol::proto::agent::v1 as pb};

use super::{globs, rules};

/// Workspace-relative paths available to this turn, used for glob attachment.
#[derive(Debug, Default)]
pub(crate) struct TurnFiles {
    relative: Vec<String>,
}

impl TurnFiles {
    fn is_empty(&self) -> bool {
        self.relative.is_empty()
    }

    fn push(&mut self, path: &str, relative_path: Option<&str>, workspaces: &[String]) {
        if let Some(relative) = turn_relative(path, relative_path, workspaces) {
            self.insert(relative);
        }
    }

    /// Folders enter the candidate list with a trailing slash so directory
    /// globs such as `docs/**` attach without pretending a folder is a file.
    fn push_folder(&mut self, path: &str, relative_path: Option<&str>, workspaces: &[String]) {
        if let Some(relative) = turn_relative(path, relative_path, workspaces) {
            self.insert(format!("{}/", relative.trim_end_matches('/')));
        }
    }

    fn insert(&mut self, relative: String) {
        if !self.relative.contains(&relative) {
            self.relative.push(relative);
        }
    }

    fn matches(&self, globs: &[String]) -> bool {
        globs::matches(globs, &self.relative)
    }
}

pub(crate) fn ide_state(user: &pb::UserMessage) -> Option<&pb::invocation_context::IdeState> {
    match user
        .selected_context
        .as_ref()?
        .invocation_context
        .as_ref()?
        .data
        .as_ref()?
    {
        pb::invocation_context::Data::IdeState(state) => Some(state),
        _ => None,
    }
}

/// Files and folders the turn exposes to the agent, relative to every
/// workspace root so globs match the same way in single- and multi-root
/// workspaces.
pub(crate) fn turn_files(context: &pb::RequestContext, user: &pb::UserMessage) -> TurnFiles {
    let workspaces = context
        .env
        .as_ref()
        .map(|env| env.workspace_paths.as_slice())
        .unwrap_or_default();
    let mut files = TurnFiles::default();
    let Some(selected) = user.selected_context.as_ref() else {
        return files;
    };
    if let Some(state) = ide_state(user) {
        for file in state
            .visible_files
            .iter()
            .chain(state.recently_viewed_files.iter())
        {
            files.push(&file.path, file.relative_path.as_deref(), workspaces);
        }
    }
    for file in &selected.files {
        files.push(&file.path, file.relative_path.as_deref(), workspaces);
    }
    for selection in &selected.code_selections {
        files.push(
            &selection.path,
            selection.relative_path.as_deref(),
            workspaces,
        );
    }
    // Folders participate as directory candidates: a rule scoped to
    // `docs/**` applies when the user points the agent at the `docs` subtree.
    for folder in &selected.folders {
        files.push_folder(&folder.path, folder.relative_path.as_deref(), workspaces);
    }
    files
}

fn turn_relative(path: &str, relative_path: Option<&str>, workspaces: &[String]) -> Option<String> {
    relative_path
        .filter(|value| !value.trim().is_empty())
        .and_then(normalize_relative)
        .or_else(|| workspace_relative(path, workspaces))
}

fn normalize_relative(path: &str) -> Option<String> {
    let path = path.trim().replace('\\', "/");
    let path = path
        .trim_start_matches("./")
        .trim_start_matches('/')
        .trim_end_matches('/');
    (!path.is_empty()).then(|| path.to_string())
}

/// Relativizes `path` against the first workspace root that has a directory
/// boundary match. Paths outside every root stay as they are so a shared
/// prefix such as `/repo` never claims `/repo2`.
fn workspace_relative(path: &str, workspaces: &[String]) -> Option<String> {
    let path = path.trim().replace('\\', "/");
    if path.is_empty() {
        return None;
    }
    for workspace in workspaces {
        let workspace = workspace.trim().replace('\\', "/");
        let workspace = workspace.trim_end_matches('/');
        if workspace.is_empty() {
            continue;
        }
        let Some(rest) = path.strip_prefix(workspace) else {
            continue;
        };
        if rest.is_empty() {
            return None;
        }
        let Some(rest) = rest.strip_prefix('/') else {
            continue;
        };
        return normalize_relative(rest);
    }
    normalize_relative(&path)
}

/// Turn-scoped rules and skills whose globs match the files of this turn.
pub(crate) fn attached_context(context: &pb::RequestContext, files: &TurnFiles) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let skills = rules::SkillIndex::new(context);
    let mut sections = Vec::new();
    let mut matched_rules = Vec::new();
    for rule in context.rules.iter().chain(context.non_file_rules.iter()) {
        if skills.covers(rule) {
            continue;
        }
        let rules::RuleKind::Globbed { globs } = rules::rule_kind(rule) else {
            continue;
        };
        if files.matches(&globs) {
            rules::push_rule_content(&mut matched_rules, rule);
        }
    }
    if !matched_rules.is_empty() {
        sections.push(format!("<rules>\n{}\n</rules>", matched_rules.join("\n")));
    }
    let matched_skills = context
        .agent_skills
        .iter()
        .filter(|skill| !skill.disable_model_invocation && !skill.globs.is_empty())
        .filter(|skill| files.matches(&globs::normalize_globs(&skill.globs)))
        .map(|skill| {
            format!(
                "<agent_skill fullPath=\"{}\">{}</agent_skill>",
                super::context::xml(&skill.full_path),
                super::context::xml(&neutralize_prompt_body(&skill.description)),
            )
        })
        .collect::<Vec<_>>();
    if !matched_skills.is_empty() {
        sections.push(format!(
            "<agent_skills>\n<available_skills>\n{}\n</available_skills>\n</agent_skills>",
            matched_skills.join("\n")
        ));
    }
    (!sections.is_empty()).then(|| sections.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{skill, typed_rule};
    use super::*;

    fn context(workspaces: &[&str]) -> pb::RequestContext {
        pb::RequestContext {
            env: Some(pb::RequestContextEnv {
                workspace_paths: workspaces.iter().map(|path| (*path).to_string()).collect(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn turn_files_prefer_workspace_relative_paths() {
        let mut context = context(&["/repo"]);
        context.rules = vec![typed_rule(
            "rust rule",
            pb::cursor_rule_type::Type::FileGlobbed(pb::CursorRuleTypeFileGlobs {
                globs: vec!["src/**/*.rs".into()],
            }),
        )];
        let user = pb::UserMessage {
            selected_context: Some(pb::SelectedContext {
                files: vec![pb::SelectedFile {
                    path: "/repo/src/main.rs".into(),
                    relative_path: Some("src/main.rs".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        let files = turn_files(&context, &user);
        let attached = attached_context(&context, &files).expect("glob rule attaches");
        assert!(attached.contains("rust rule"));
        assert!(attached.contains("<rules>"));
    }

    #[test]
    fn globbed_skills_attach_by_turn_file() {
        let mut context = context(&["/repo"]);
        context.agent_skills = vec![skill(
            "/repo/.cursor/skills/ts/SKILL.md",
            "TypeScript guidance",
            "body",
            &["src/**/*.ts"],
        )];
        let user = pb::UserMessage {
            selected_context: Some(pb::SelectedContext {
                files: vec![pb::SelectedFile {
                    path: "/repo/src/app.ts".into(),
                    relative_path: Some("src/app.ts".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        let files = turn_files(&context, &user);
        let attached = attached_context(&context, &files).expect("glob skill attaches");
        assert!(attached.contains("TypeScript guidance"));
    }
}
