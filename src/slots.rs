use crate::shortcuts::Action;

pub fn reconcile<T: Copy + Eq>(slots: &mut Vec<Option<T>>, windows: &[T]) {
    for slot in slots.iter_mut() {
        if slot.is_some_and(|window| !windows.contains(&window)) {
            *slot = None;
        }
    }
    for &window in windows {
        let entry = Some(window);
        if slots.contains(&entry) {
            continue;
        }
        if let Some(empty) = slots.iter_mut().find(|slot| slot.is_none()) {
            *empty = entry;
        } else {
            slots.push(entry);
        }
    }
    while slots.last() == Some(&None) {
        slots.pop();
    }
}

/// Réattribue les numéros dans l’ordre donné (numéros de slot à partir de 1).
/// Les fenêtres absentes de `order` gardent leur ordre relatif, à la suite.
pub fn reorder<T: Copy + Eq>(slots: &mut Vec<Option<T>>, order: &[usize]) {
    let mut windows: Vec<T> = order
        .iter()
        .filter_map(|&number| slots.get(number.checked_sub(1)?).copied().flatten())
        .collect();
    windows.dedup();
    let remaining: Vec<T> = slots
        .iter()
        .flatten()
        .copied()
        .filter(|window| !windows.contains(window))
        .collect();
    windows.extend(remaining);
    *slots = windows.into_iter().map(Some).collect();
}

pub fn target<T: Copy + Eq>(slots: &[Option<T>], current: Option<T>, action: Action) -> Option<T> {
    let first = || slots.iter().flatten().next().copied();
    // `before` ends with the current window, so cycling wraps back to it last.
    let split = current
        .and_then(|window| slots.iter().position(|slot| *slot == Some(window)))
        .and_then(|index| slots.split_at_checked(index + 1));
    match (action, split) {
        (Action::Slot(index), _) => slots.get(index).copied().flatten(),
        (Action::Next, Some((before, after))) => {
            after.iter().chain(before).flatten().next().copied()
        }
        (Action::Previous, Some((before, after))) => {
            let (current, earlier) = before.split_last()?;
            earlier
                .iter()
                .rev()
                .chain(after.iter().rev())
                .chain(Some(current))
                .flatten()
                .next()
                .copied()
        }
        (Action::Previous, None) => slots.iter().rev().flatten().next().copied(),
        (Action::Next | Action::Leader, _) => first(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surviving_windows_keep_their_slots_when_a_client_closes_or_opens() {
        let mut slots = Vec::new();
        reconcile(&mut slots, &[10, 20, 30]);
        reconcile(&mut slots, &[30, 10]);
        assert_eq!(target(&slots, None, Action::Slot(1)), None);
        assert_eq!(target(&slots, None, Action::Slot(2)), Some(30));
        reconcile(&mut slots, &[40, 30, 10]);
        assert_eq!(slots, [Some(10), Some(40), Some(30)]);
    }

    #[test]
    fn reordering_renumbers_windows_and_keeps_unlisted_ones() {
        let mut slots = vec![Some(10), None, Some(30), Some(40)];
        reorder(&mut slots, &[4, 1, 3]);
        assert_eq!(slots, [Some(40), Some(10), Some(30)]);
        reorder(&mut slots, &[3, 9]);
        assert_eq!(slots, [Some(30), Some(40), Some(10)]);
    }

    #[test]
    fn cycling_wraps_and_skips_empty_slots() {
        let slots = [Some(10), None, Some(30)];
        assert_eq!(target(&slots, Some(10), Action::Next), Some(30));
        assert_eq!(target(&slots, Some(30), Action::Next), Some(10));
        assert_eq!(target(&slots, Some(10), Action::Previous), Some(30));
        assert_eq!(target(&slots, None, Action::Previous), Some(30));
        assert_eq!(target::<i32>(&[], None, Action::Next), None);
    }

    #[test]
    fn cycling_from_the_middle_and_with_a_single_window() {
        let slots = [Some(10), Some(20), Some(30)];
        assert_eq!(target(&slots, Some(20), Action::Next), Some(30));
        assert_eq!(target(&slots, Some(20), Action::Previous), Some(10));
        assert_eq!(target(&slots, Some(30), Action::Previous), Some(20));
        assert_eq!(target(&slots, Some(99), Action::Next), Some(10));
        assert_eq!(target(&[Some(10)], Some(10), Action::Next), Some(10));
        assert_eq!(target(&[Some(10)], Some(10), Action::Previous), Some(10));
        assert_eq!(target(&slots, Some(20), Action::Leader), Some(10));
        assert_eq!(target(&slots, None, Action::Slot(5)), None);
    }
}
