//! Learning which button is which by having them pressed one at a time, in layout order.

/// What has been pressed for each place so far; `None` is a place that was skipped.
pub type Got = Vec<Option<usize>>;

/// The pins found and the places they sit, leaving out skipped buttons. `pins` are those of the temporary setup.
pub fn found_pins(order: &[(u8, u8)], got: &Got, pins: &[u8]) -> (Vec<u8>, Vec<(u8, u8)>) {
    order.iter().zip(got).filter_map(|(&place, key)| Some((*pins.get((*key)?)?, place))).unzip()
}

/// Where each key sits after being pressed for a place. Keys nobody pressed take the places left over.
pub fn mapped_layout(order: &[(u8, u8)], got: &Got) -> Vec<(u8, u8)> {
    let mut out: Vec<Option<(u8, u8)>> = vec![None; order.len()];
    for (&place, key) in order.iter().zip(got) {
        if let Some(slot) = key.and_then(|k| out.get_mut(k)) {
            *slot = Some(place);
        }
    }
    let used: Vec<(u8, u8)> = out.iter().flatten().copied().collect();
    let mut spare = order.iter().copied().filter(|p| !used.contains(p));
    out.into_iter().filter_map(|p| p.or_else(|| spare.next())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORDER: [(u8, u8); 3] = [(0, 0), (0, 1), (0, 2)];

    #[test]
    fn a_skipped_button_is_left_out_of_the_pins() {
        let (pins, places) = found_pins(&ORDER, &vec![Some(2), None, Some(0)], &[7, 8, 9]);
        assert_eq!(pins, [9, 7]);
        assert_eq!(places, [(0, 0), (0, 2)]);
    }

    #[test]
    fn keys_nobody_pressed_take_the_places_left() {
        assert_eq!(mapped_layout(&ORDER, &vec![Some(2), Some(1), Some(0)]), [(0, 2), (0, 1), (0, 0)]);
        assert_eq!(mapped_layout(&ORDER, &vec![Some(2), None, None]), [(0, 1), (0, 2), (0, 0)]);
    }
}
