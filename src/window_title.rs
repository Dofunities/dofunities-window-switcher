use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub struct Character<'a> {
    pub name: &'a str,
    pub class: &'a str,
}

pub fn character_from_title(title: &str) -> Option<Character<'_>> {
    let mut fields = title.rsplitn(4, " - ");
    let channel = fields.next()?.trim();
    let version = fields.next()?.trim();
    let class = fields.next()?.trim();
    let name = fields.next()?.trim();
    if !channel.eq_ignore_ascii_case("Release")
        || !version.contains('.')
        || !version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        || class.is_empty()
        || name.is_empty()
    {
        return None;
    }
    Some(Character { name, class })
}

pub fn account_name(title: &str) -> &str {
    character_from_title(title).map_or(title, |character| character.name)
}

pub fn leader_slot(windows: &[(usize, String)], leader: &str) -> Option<usize> {
    windows
        .iter()
        .find(|(_, title)| !leader.is_empty() && account_name(title) == leader)
        .or_else(|| windows.first())
        .map(|(slot, _)| slot - 1)
}

pub fn invitation_commands(
    windows: &[(usize, String)],
    leader: &str,
) -> Result<(usize, String), String> {
    let slot = leader_slot(windows, leader).ok_or("Aucune fenêtre Dofus ouverte.")?;
    let leader_title = &windows
        .iter()
        .find(|(number, _)| *number == slot + 1)
        .ok_or("La fenêtre du chef n’est plus disponible.")?
        .1;
    let leader_name = character_from_title(leader_title)
        .ok_or("Impossible d’identifier le personnage du chef dans son titre de fenêtre.")?
        .name;
    let mut names = std::collections::HashSet::new();
    let mut commands = Vec::new();
    for (_, title) in windows {
        let character = character_from_title(title)
            .ok_or_else(|| format!("Impossible d’identifier le personnage : {title}"))?;
        if character.name.eq_ignore_ascii_case(leader_name) {
            continue;
        }
        if !character
            .name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-')
        {
            return Err(format!(
                "Nom de personnage incompatible avec /invite : {}",
                character.name
            ));
        }
        if names.insert(character.name.to_lowercase()) {
            commands.push(format!("/invite {}", character.name));
        }
    }
    if commands.is_empty() {
        return Err("Aucun autre personnage ouvert à inviter.".into());
    }
    Ok((slot, commands.join("; ")))
}

#[cfg(any(windows, target_os = "macos"))]
pub fn print_windows(windows: &[(usize, String)]) {
    if windows.is_empty() {
        println!("Aucune fenêtre Dofus détectée.");
        return;
    }
    println!("Fenêtres Dofus détectées :");
    for (slot, title) in windows {
        println!("  {slot} : {}", describe_title(title));
    }
}

fn describe_title(title: &str) -> impl fmt::Display + '_ {
    fmt::from_fn(move |out| match character_from_title(title) {
        Some(Character { name, class }) => {
            write!(out, "Personnage : {name:?} | Classe : {class:?}")
        }
        None => write!(out, "{title:?} (personnage et classe non détectés)"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitations_include_all_open_characters_except_the_effective_leader() {
        let names = [
            "Leader",
            "CharacterTwo",
            "CharacterThree",
            "CharacterFour",
            "CharacterFive",
            "CharacterSix",
            "CharacterSeven",
            "CharacterEight",
        ];
        let windows: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(index, name)| (index + 1, format!("{name} - Sadida - 3.8.4.9 - Release")))
            .collect();
        assert_eq!(
            invitation_commands(&windows, "Leader").unwrap(),
            (0, "/invite CharacterTwo; /invite CharacterThree; /invite CharacterFour; /invite CharacterFive; /invite CharacterSix; /invite CharacterSeven; /invite CharacterEight".into()),
        );
        let (slot, text) = invitation_commands(&windows, "CharacterFour").unwrap();
        assert_eq!(slot, 3);
        assert!(text.contains("/invite Leader"));
        assert!(!text.contains("/invite CharacterFour"));
        assert_eq!(
            invitation_commands(&windows, "Absent").unwrap(),
            invitation_commands(&windows, "Leader").unwrap(),
        );
    }

    #[test]
    fn invitations_deduplicate_names_and_reject_unknown_or_unsafe_targets() {
        let mut windows = vec![
            (1, "Chef - Sadida - 3.8.4.9 - Release".into()),
            (3, "Invité - Crâ - 3.8.4.9 - Release".into()),
            (4, "invité - Crâ - 3.8.4.9 - Release".into()),
        ];
        assert_eq!(
            invitation_commands(&windows, "Chef").unwrap(),
            (0, "/invite Invité".into())
        );
        assert!(invitation_commands(&windows[..1], "Chef").is_err());
        assert!(invitation_commands(&[], "Chef").is_err());
        for title in [
            "Dofus",
            "Nom;commande - Crâ - 3.8.4.9 - Release",
            "Nom\ncommande - Crâ - 3.8.4.9 - Release",
        ] {
            windows[1].1 = title.into();
            assert!(invitation_commands(&windows, "Chef").is_err());
        }
    }

    #[test]
    fn leader_follows_account_across_reordering_and_falls_back_when_absent() {
        let windows = vec![
            (1, "Alice - Sadida - 3.8.4.9 - Release".into()),
            (2, "Bob - Crâ - 3.8.4.9 - Release".into()),
        ];
        assert_eq!(leader_slot(&windows, "Bob"), Some(1));
        let reordered = vec![(1, windows[1].1.clone()), (2, windows[0].1.clone())];
        assert_eq!(leader_slot(&reordered, "Bob"), Some(0));
        assert_eq!(leader_slot(&windows[..1], "Bob"), Some(0));
        assert_eq!(leader_slot(&[], "Bob"), None);
    }

    #[test]
    fn displays_character_and_class_from_the_dofus_release_title() {
        assert_eq!(
            describe_title("Exemple-Doku - Sadida - 3.8.4.9 - Release").to_string(),
            "Personnage : \"Exemple-Doku\" | Classe : \"Sadida\""
        );
    }

    #[test]
    fn extracts_from_the_right_to_preserve_the_character_name() {
        assert_eq!(
            character_from_title("Exemple - Test - Crâ - 3.8.4.9 - Release"),
            Some(Character {
                name: "Exemple - Test",
                class: "Crâ"
            })
        );
    }

    #[test]
    fn does_not_guess_missing_character_or_class() {
        for title in [
            "Dofus",
            "Dofus - 3.8.4.9 - Release",
            "Exemple -  - 3.8.4.9 - Release",
            "Exemple - Sadida - inconnu - Release",
        ] {
            assert_eq!(character_from_title(title), None, "{title}");
        }
        assert_eq!(
            describe_title("Dofus").to_string(),
            "\"Dofus\" (personnage et classe non détectés)"
        );
    }
}
