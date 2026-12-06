//! Notices for the player: saves, loads, scenario reports, errors. Each
//! shows under the time bar for a while after it arrives, then fades.

use std::collections::HashMap;
use std::time::Instant;

use bevy::prelude::*;

/// How long a notice stays, seconds (longer ones, like a scenario's relax
/// report, get more time).
const SHOW_S: f32 = 8.0;
const PER_LINE_S: f32 = 3.0;

#[derive(Component)]
pub(crate) struct NoticeText;

/// The notices' window, hidden while there is nothing to say (so it takes
/// no room).
#[derive(Component)]
pub(crate) struct NoticeRoot;

/// When each notice id was first seen.
#[derive(Default)]
pub(crate) struct Seen(HashMap<u64, Instant>);

pub(crate) fn spawn_notices(mut commands: Commands) {
    // A window docked under the milestone strip, so notices never cover
    // anything (`windows.rs`).
    commands
        .spawn((NoticeRoot, crate::ui::windows::Win::new("notices", crate::ui::windows::Dock::Top, 3), Node { display: Display::None, ..default() }))
        .with_children(|root| {
            root.spawn((
                NoticeText,
                Text::new(""),
                TextFont { font_size: FontSize::Px(14.0), ..default() },
                TextColor(crate::ui::bright()),
                TextLayout { justify: Justify::Center, ..default() },
                BackgroundColor(crate::ui::panel_bg().with_alpha(0.0)),
                Node { padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)), ..default() },
            ));
        });
}

pub(crate) fn update_notices(
    latest: Res<crate::ui::Latest>,
    mut seen: Local<Seen>,
    mut text: Query<(&mut Text, &mut TextColor, &mut BackgroundColor), With<NoticeText>>,
    mut root: Query<&mut Node, With<NoticeRoot>>,
) {
    let Ok((mut text, mut colour, mut bg)) = text.single_mut() else { return };
    let Some(frame) = &latest.0 else { return };
    let now = Instant::now();
    let mut shown: Vec<&str> = Vec::new();
    let mut fade = 0.0f32;
    for (id, msg) in &frame.notices {
        let first = *seen.0.entry(*id).or_insert(now);
        let life = SHOW_S + PER_LINE_S * msg.lines().count().saturating_sub(1) as f32;
        let age = (now - first).as_secs_f32();
        if age < life {
            shown.push(msg);
            fade = fade.max((life - age).min(1.0));
        }
    }
    let joined = shown.join("\n");
    if let Ok(mut n) = root.single_mut() {
        let display = if joined.is_empty() { Display::None } else { Display::Flex };
        if n.display != display {
            n.display = display;
        }
    }
    if text.0 != joined {
        text.0 = joined;
    }
    // The theme's colours (a reload changes them), faded.
    colour.0 = crate::ui::bright().with_alpha(fade);
    bg.0 = crate::ui::panel_bg().with_alpha(0.86 * fade);
}
