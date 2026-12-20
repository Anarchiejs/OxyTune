//! Stateful shuffled walk through a playlist.
//!
//! A cycle is one Fisher-Yates shuffle of every playlist position. The queue
//! keeps a cursor (`current`), a back stack (`history`) and the already
//! shuffled remaining slots (`upcoming`). This makes `previous`/`next` operate
//! on the same walk instead of reshuffling on every navigation.
//!
//! When a cycle is exhausted, a new shuffle is started. With at least two
//! distinct tracks, the first track of the new cycle is guaranteed not to be
//! the same track as the last played one. Duplicate playlist positions remain
//! distinct positions.

use std::collections::{HashMap, VecDeque};

use rand::{seq::SliceRandom, Rng};

use crate::playlist::PlaylistTrack;

/// One entry in the shuffled walk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedTrack {
    /// The selected playlist entry.
    pub track: PlaylistTrack,
    /// One-based cycle number. It increases after every new shuffle.
    pub cycle: u64,
    /// Zero-based position within the current cycle.
    pub position_in_cycle: usize,
    /// Number of scheduled entries in the current cycle.
    pub cycle_len: usize,
    /// Zero-based index of this occurrence in the current playlist listing.
    /// Duplicate URIs stay distinct through this index.
    pub playlist_index: usize,
}

/// What [`ShuffledQueue::sync_playlist`] changed in the remaining queue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueSyncReport {
    /// New playlist positions inserted into the remaining queue.
    pub added: usize,
    /// Repeated occurrences of tracks no longer present in the playlist that
    /// were actually removed from the remaining queue.
    pub removed: usize,
    /// Number of entries left in `upcoming` after the merge.
    pub remaining: usize,
}

/// A repeat-forever, reversible walk over a playlist in shuffled or ordered mode.
#[derive(Debug, Clone)]
pub struct ShuffledQueue {
    tracks: Vec<PlaylistTrack>,
    upcoming: VecDeque<QueuedTrack>,
    history: Vec<QueuedTrack>,
    current: Option<QueuedTrack>,
    cycle: u64,
    shuffle: bool,
}

impl ShuffledQueue {
    /// Creates a queue and performs the first Fisher-Yates shuffle.
    pub fn new<R: Rng + ?Sized>(tracks: Vec<PlaylistTrack>, rng: &mut R) -> Self {
        Self::new_with_shuffle(tracks, rng, true)
    }

    /// Creates a queue in shuffled mode (`true`) or playlist order (`false`).
    pub fn new_with_shuffle<R: Rng + ?Sized>(
        tracks: Vec<PlaylistTrack>,
        rng: &mut R,
        shuffle: bool,
    ) -> Self {
        let mut queue = Self {
            tracks,
            upcoming: VecDeque::new(),
            history: Vec::new(),
            current: None,
            cycle: 0,
            shuffle,
        };
        if !queue.tracks.is_empty() {
            queue.start_cycle(rng, None);
        }
        queue
    }

    /// Whether future cycles are shuffled (`true`) or in playlist order (`false`).
    pub fn shuffle_enabled(&self) -> bool {
        self.shuffle
    }

    /// Advances to the next track, pushing the current one onto history.
    ///
    /// When the remaining shuffled order is empty, a new cycle is shuffled
    /// first. The first track of that new cycle is not the last played track
    /// when the playlist contains at least two distinct track URIs. An empty
    /// playlist returns `None`.
    pub fn next<R: Rng + ?Sized>(&mut self, rng: &mut R) -> Option<QueuedTrack> {
        if self.tracks.is_empty() {
            return None;
        }
        if self.upcoming.is_empty() {
            let last = self.last_played_uri();
            self.start_cycle(rng, last);
        }
        let entry = self.upcoming.pop_front()?;
        if let Some(previous) = self.current.replace(entry.clone()) {
            if self.shuffle {
                self.push_history(previous);
            }
        }
        Some(entry)
    }

    /// Returns the track that will follow the current one without consuming it.
    ///
    /// This may prepare the next shuffled cycle when the current one has no
    /// remaining entries. A backend uses the returned track as a lookahead.
    pub fn peek_next<R: Rng + ?Sized>(&mut self, rng: &mut R) -> Option<&QueuedTrack> {
        if self.tracks.is_empty() {
            return None;
        }
        if self.upcoming.is_empty() {
            let last = self.last_played_uri();
            self.start_cycle(rng, last);
        }
        self.upcoming.front()
    }

    /// Returns the next remaining entry of the current cycle, if any, without
    /// starting a new cycle. This is used by one-pass playback and tests.
    pub fn peek_next_in_current_cycle(&self) -> Option<&QueuedTrack> {
        let front = self.upcoming.front()?;
        match &self.current {
            Some(current) if front.cycle != current.cycle => None,
            _ => Some(front),
        }
    }

    /// Advances within the current cycle only. Returns `None` at the end of the
    /// cycle without starting a new one.
    pub fn next_in_current_cycle(&mut self) -> Option<QueuedTrack> {
        let front = self.upcoming.front()?;
        if let Some(current) = &self.current {
            if front.cycle != current.cycle {
                return None;
            }
        }
        let entry = self.upcoming.pop_front()?;
        if let Some(previous) = self.current.replace(entry.clone()) {
            self.push_history(previous);
        }
        Some(entry)
    }

    /// Moves back to the previously played track.
    ///
    /// The current track is put at the front of the remaining order, so a
    /// subsequent [`next`](Self::next) returns it again without reshuffling or
    /// losing the rest of the cycle. Returns `None` when there is no history.
    pub fn previous(&mut self) -> Option<QueuedTrack> {
        if !self.shuffle {
            return self.previous_ordered();
        }
        let previous = self.history.pop()?;
        if let Some(current) = self.current.take() {
            self.upcoming.push_front(current);
        }
        self.current = Some(previous.clone());
        Some(previous)
    }

    /// Ordered Previous always follows the playlist position, wrapping at the
    /// first item. It never consults shuffled history: the old current is put
    /// back at the front of `upcoming`, and the new predecessor is removed
    /// from `upcoming` if it was already there.
    fn previous_ordered(&mut self) -> Option<QueuedTrack> {
        if self.tracks.len() <= 1 {
            return None;
        }
        let old_current = self.current.clone()?;
        let current_index = self.occurrence_index(&old_current)?;
        let len = self.tracks.len();
        let previous_index = (current_index + len - 1) % len;
        let previous_track = self.tracks[previous_index].clone();
        if let Some(index) = self
            .upcoming
            .iter()
            .position(|entry| entry.playlist_index == previous_index)
        {
            self.upcoming.remove(index);
        }
        self.upcoming.push_front(old_current);
        let previous = QueuedTrack {
            track: previous_track,
            cycle: self.cycle.max(1),
            position_in_cycle: 0,
            cycle_len: len,
            playlist_index: previous_index,
        };
        self.current = Some(previous.clone());
        Some(previous)
    }

    /// Makes the first remaining occurrence of `uri` the current prepared track.
    ///
    /// Used when a saved playback session is resumed at startup. The displaced
    /// current slot is put at the front of the remaining order so the cycle
    /// still contains every playlist position exactly once. History is cleared
    /// because the restored point is the start of a new run. Returns `false`
    /// when the URI no longer exists in the playlist.
    pub fn resume_at_uri(&mut self, uri: &str) -> bool {
        if !self.shuffle {
            if self
                .current
                .as_ref()
                .is_some_and(|current| current.track.uri == uri)
            {
                self.history.clear();
                return true;
            }
            let Some(index) = self.tracks.iter().position(|track| track.uri == uri) else {
                return false;
            };
            let len = self.tracks.len();
            let mut order = Vec::with_capacity(len);
            order.extend(
                self.tracks[index..]
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(offset, track)| (index + offset, track)),
            );
            order.extend(self.tracks[..index].iter().cloned().enumerate());
            self.install_cycle(order);
            return true;
        }
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.track.uri == uri)
        {
            self.history.clear();
            return true;
        }
        let Some(index) = self.upcoming.iter().position(|slot| slot.track.uri == uri) else {
            return false;
        };
        let Some(chosen) = self.upcoming.remove(index) else {
            return false;
        };
        if let Some(previous) = self.current.replace(chosen) {
            self.upcoming.push_front(previous);
        }
        self.history.clear();
        true
    }

    /// Switches between shuffled and playlist-order playback without stopping
    /// the current track.
    ///
    /// The current track stays current. The rest of the upcoming queue is
    /// rebuilt from the playlist: in playlist order when shuffle is disabled,
    /// or in a fresh random order when it is enabled. History is cleared
    /// because this starts a fresh cycle.
    pub fn set_shuffle<R: Rng + ?Sized>(&mut self, enabled: bool, rng: &mut R) {
        if self.shuffle == enabled {
            return;
        }
        self.shuffle = enabled;
        self.history.clear();
        if self.tracks.is_empty() {
            self.current = None;
            self.upcoming.clear();
            self.cycle = 0;
            return;
        }
        let len = self.tracks.len();
        let Some(current) = self.current.clone() else {
            self.start_cycle(rng, None);
            return;
        };
        let Some(current_index) = self.occurrence_index(&current) else {
            // The current track was removed from the playlist while playing.
            // Keep it current and queue a fresh cycle for everything else.
            let mut order = self.indexed_tracks();
            if enabled {
                order.shuffle(rng);
            }
            self.install_upcoming_cycle(order);
            return;
        };

        let natural_rest: Vec<(usize, PlaylistTrack)> = (0..len)
            .cycle()
            .skip(current_index + 1)
            .take(len - 1)
            .map(|index| (index, self.tracks[index].clone()))
            .collect();
        let mut rest = if enabled {
            let mut rest = natural_rest.clone();
            rest.shuffle(rng);
            if rest.len() > 1 && rest == natural_rest {
                rest.rotate_left(1);
            }
            rest
        } else {
            natural_rest
        };

        let mut order = Vec::with_capacity(len);
        order.push((current_index, current.track));
        order.append(&mut rest);
        self.install_cycle(order);
    }

    /// The original playlist listing in its current order.
    pub fn playlist_tracks(&self) -> &[PlaylistTrack] {
        &self.tracks
    }

    /// The upcoming queue in the order it will be played.
    pub fn upcoming_entries(&self) -> impl Iterator<Item = &QueuedTrack> {
        self.upcoming.iter()
    }

    /// Moves an upcoming entry to another position without disturbing the
    /// current track or the back history. Returns `false` for invalid or
    /// no-op positions.
    pub fn move_upcoming(&mut self, from: usize, to: usize) -> bool {
        let len = self.upcoming.len();
        if from >= len || to >= len || from == to {
            return false;
        }
        let Some(entry) = self.upcoming.remove(from) else {
            return false;
        };
        self.upcoming.insert(to, entry);
        true
    }

    /// Makes the first upcoming occurrence of `uri` the next track. If it is
    /// not in the future queue but exists in the playlist, a manual occurrence
    /// is inserted at the front. The current track keeps playing.
    pub fn make_upcoming_next(&mut self, uri: &str) -> bool {
        if let Some(index) = self
            .upcoming
            .iter()
            .position(|entry| entry.track.uri == uri)
        {
            return if index == 0 {
                true
            } else {
                self.move_upcoming(index, 0)
            };
        }
        if self
            .current
            .as_ref()
            .is_some_and(|entry| entry.track.uri == uri)
        {
            return false;
        }
        let Some((playlist_index, track)) = self
            .tracks
            .iter()
            .enumerate()
            .find(|(_, track)| track.uri == uri)
            .map(|(index, track)| (index, track.clone()))
        else {
            return false;
        };
        let cycle = self
            .current
            .as_ref()
            .map(|entry| entry.cycle)
            .unwrap_or(self.cycle);
        let cycle_len = self
            .current
            .as_ref()
            .map(|entry| entry.cycle_len)
            .unwrap_or(self.tracks.len());
        self.upcoming.push_front(QueuedTrack {
            track,
            cycle,
            position_in_cycle: 0,
            cycle_len,
            playlist_index,
        });
        true
    }

    /// Immediately makes an upcoming entry current. In shuffle mode the rest
    /// of the shuffled future is rotated so the selected entry's followers
    /// come first; in ordered mode the cycle is re-anchored to the playlist
    /// position and follows playlist order. Returns the new current entry.
    pub fn play_upcoming(&mut self, index: usize) -> Option<QueuedTrack> {
        if index >= self.upcoming.len() {
            return None;
        }
        if self.shuffle {
            let mut leading = VecDeque::with_capacity(index);
            for _ in 0..index {
                leading.push_back(self.upcoming.pop_front()?);
            }
            let selected = self.upcoming.pop_front()?;
            self.upcoming.append(&mut leading);
            if let Some(previous) = self.current.replace(selected.clone()) {
                self.push_history(previous);
            }
            return Some(selected);
        }
        let selected = self.upcoming.get(index)?.clone();
        let playlist_index = self.occurrence_index(&selected)?;
        let len = self.tracks.len();
        let order: Vec<(usize, PlaylistTrack)> = (0..len)
            .map(|offset| {
                let index = (playlist_index + offset) % len;
                (index, self.tracks[index].clone())
            })
            .collect();
        self.install_cycle(order);
        self.current.clone()
    }

    /// Jumps directly to a playlist track selected in search. In ordered mode
    /// the cycle re-anchors to its playlist position; in shuffle mode an
    /// upcoming occurrence is rotated into place, otherwise a fresh shuffled
    /// cycle starts with the selected track. Selecting the current track
    /// leaves the queue intact and returns it for a restart at 0:00.
    pub fn play_playlist_track<R: Rng + ?Sized>(
        &mut self,
        uri: &str,
        rng: &mut R,
    ) -> Option<QueuedTrack> {
        if self
            .current
            .as_ref()
            .is_some_and(|entry| entry.track.uri == uri)
        {
            return self.current.clone();
        }
        if !self.shuffle {
            let selected_index = self
                .upcoming
                .iter()
                .find(|entry| entry.track.uri == uri)
                .and_then(|entry| self.occurrence_index(entry))
                .or_else(|| self.tracks.iter().position(|track| track.uri == uri))?;
            let len = self.tracks.len();
            let order: Vec<(usize, PlaylistTrack)> = (0..len)
                .map(|offset| {
                    let index = (selected_index + offset) % len;
                    (index, self.tracks[index].clone())
                })
                .collect();
            self.install_cycle(order);
            return self.current.clone();
        }
        if let Some(index) = self
            .upcoming
            .iter()
            .position(|entry| entry.track.uri == uri)
        {
            return self.play_upcoming(index);
        }
        let selected_index = self.tracks.iter().position(|track| track.uri == uri)?;
        let selected = (selected_index, self.tracks[selected_index].clone());
        let mut rest: Vec<(usize, PlaylistTrack)> = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != selected_index)
            .map(|(index, track)| (index, track.clone()))
            .collect();
        rest.shuffle(rng);
        let mut order = Vec::with_capacity(rest.len() + 1);
        order.push(selected);
        order.append(&mut rest);
        self.install_cycle(order);
        self.current.clone()
    }

    /// The track currently at the queue cursor.
    pub fn current(&self) -> Option<&QueuedTrack> {
        self.current.as_ref()
    }

    /// Number of entries that can still be navigated forward to, including
    /// entries pushed back by [`previous`](Self::previous).
    pub fn upcoming_len(&self) -> usize {
        self.upcoming.len()
    }

    /// Number of entries on the back stack.
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Whether Previous has a different queued track to go to. In ordered
    /// mode it follows playlist positions; in shuffle mode it follows the
    /// actual shuffled history.
    pub fn can_go_previous(&self) -> bool {
        if self.shuffle {
            !self.history.is_empty()
        } else {
            self.tracks.len() > 1
        }
    }

    /// Number of playlist entries, including duplicates.
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether the playlist has no entries.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// The latest one-based cycle number, or zero for an empty queue.
    pub fn cycle(&self) -> u64 {
        self.cycle
    }

    /// Merges a fresh playlist listing into the remaining shuffled queue.
    ///
    /// * Existing future entries keep their relative order.
    /// * The current track and history are never disturbed.
    /// * New occurrences (including extra copies of duplicate tracks) are
    ///   inserted at random positions among the remaining entries.
    /// * Removed occurrences are dropped from the remaining order when
    ///   possible. Already played entries and the current track are untouched.
    /// * When `protect_first` is true, the first remaining entry is kept in
    ///   place and cannot be removed. The playback runtime uses this while a
    ///   lookahead track has already been queued in Spotify Soloist.
    ///
    /// New entries are assigned to the active cycle if the walk is in one;
    /// they therefore play before that cycle is reshuffled. The `cycle_len`
    /// and position metadata are renumbered for the active cycle.
    pub fn sync_playlist<R: Rng + ?Sized>(
        &mut self,
        new_tracks: Vec<PlaylistTrack>,
        rng: &mut R,
        protect_first: bool,
    ) -> QueueSyncReport {
        let old_counts = count_uris(&self.tracks);
        let mut old_remaining = old_counts.clone();
        let mut added = Vec::new();
        for (new_index, track) in new_tracks.iter().enumerate() {
            match old_remaining.get_mut(&track.uri) {
                Some(count) if *count > 0 => *count -= 1,
                _ => added.push((new_index, track.clone())),
            }
        }

        let new_counts = count_uris(&new_tracks);
        let mut removals: HashMap<String, usize> = HashMap::new();
        let mut removed_total = 0_usize;
        for (uri, old_count) in &old_counts {
            let new_count = new_counts.get(uri).copied().unwrap_or(0);
            if *old_count > new_count {
                let difference = old_count - new_count;
                removals.insert(uri.clone(), difference);
                removed_total += difference;
            }
        }

        self.tracks = new_tracks;
        self.refresh_playlist_indices();

        if self.current.is_none() {
            // There is no active walk to preserve. Rebuild the schedule from
            // the new playlist (normally this branch is only used in tests).
            self.upcoming.clear();
            self.history.clear();
            if !self.tracks.is_empty() {
                self.start_cycle(rng, None);
            }
            return QueueSyncReport {
                added: added.len(),
                removed: removed_total,
                remaining: self.upcoming.len(),
            };
        }

        if !self.shuffle {
            return self.sync_ordered_cycle(protect_first, added.len(), removed_total);
        }

        let mut removed_actual = 0_usize;
        let mut kept = VecDeque::with_capacity(self.upcoming.len());
        for (index, slot) in self.upcoming.drain(..).enumerate() {
            if protect_first && index == 0 {
                kept.push_back(slot);
                continue;
            }
            if let Some(count) = removals.get_mut(&slot.track.uri) {
                if *count > 0 {
                    *count -= 1;
                    removed_actual += 1;
                    continue;
                }
            }
            kept.push_back(slot);
        }
        self.upcoming = kept;

        let target_cycle = self
            .upcoming
            .front()
            .map(|slot| slot.cycle)
            .or_else(|| self.current.as_ref().map(|current| current.cycle))
            .unwrap_or(self.cycle.max(1));
        let protected_prefix = usize::from(protect_first && !self.upcoming.is_empty());
        let added_count = added.len();
        let target_base_len = self
            .current
            .as_ref()
            .filter(|current| current.cycle == target_cycle)
            .map(|current| current.cycle_len)
            .into_iter()
            .chain(
                self.upcoming
                    .iter()
                    .filter(|slot| slot.cycle == target_cycle)
                    .map(|slot| slot.cycle_len),
            )
            .max()
            .unwrap_or(0);
        let target_next_position = self
            .current
            .as_ref()
            .filter(|current| current.cycle == target_cycle)
            .map(|current| current.position_in_cycle + 1)
            .into_iter()
            .chain(
                self.upcoming
                    .iter()
                    .filter(|slot| slot.cycle == target_cycle)
                    .map(|slot| slot.position_in_cycle + 1),
            )
            .max()
            .unwrap_or(target_base_len)
            .max(target_base_len);
        let target_total_len = target_base_len + added_count;
        for (offset, (_new_index, track)) in added.into_iter().enumerate() {
            let index = rng.gen_range(protected_prefix..=self.upcoming.len());
            self.upcoming.insert(
                index,
                QueuedTrack {
                    track,
                    cycle: target_cycle,
                    position_in_cycle: target_next_position + offset,
                    cycle_len: target_total_len,
                    playlist_index: _new_index,
                },
            );
        }
        if target_total_len > 0 {
            if let Some(current) = self.current.as_mut() {
                if current.cycle == target_cycle {
                    current.cycle_len = target_total_len;
                }
            }
            for slot in self.upcoming.iter_mut() {
                if slot.cycle == target_cycle {
                    slot.cycle_len = target_total_len;
                }
            }
        }

        self.refresh_playlist_indices();
        QueueSyncReport {
            added: added_count,
            removed: removed_actual,
            remaining: self.upcoming.len(),
        }
    }

    fn sync_ordered_cycle(
        &mut self,
        protect_first: bool,
        added: usize,
        removed: usize,
    ) -> QueueSyncReport {
        let pinned_uri = protect_first
            .then(|| self.upcoming.front().map(|entry| entry.track.uri.clone()))
            .flatten();
        if self.tracks.is_empty() {
            self.current = None;
            self.upcoming.clear();
            self.history.clear();
            return QueueSyncReport {
                added,
                removed,
                remaining: 0,
            };
        }
        let Some(current) = self.current.as_ref().cloned() else {
            let order = self.indexed_tracks();
            self.install_upcoming_cycle(order);
            return QueueSyncReport {
                added,
                removed,
                remaining: self.upcoming.len(),
            };
        };
        let Some(current_index) = self.occurrence_index(&current) else {
            // The current track was removed from the playlist: keep it
            // playing and restart ordered options from the first position.
            self.history.clear();
            let order = self.indexed_tracks();
            self.install_upcoming_cycle(order);
            return QueueSyncReport {
                added,
                removed,
                remaining: self.upcoming.len(),
            };
        };

        let len = self.tracks.len();
        let natural_rest: Vec<(usize, PlaylistTrack)> = (0..len - 1)
            .map(|offset| {
                let index = (current_index + 1 + offset) % len;
                (index, self.tracks[index].clone())
            })
            .collect();
        let mut upcoming_order = natural_rest.clone();
        if let Some(uri) = pinned_uri {
            if let Some(index) = upcoming_order
                .iter()
                .position(|(_, track)| track.uri == uri)
            {
                let pinned = upcoming_order.remove(index);
                upcoming_order.insert(0, pinned);
            }
        }
        self.cycle = self.cycle.saturating_add(1);
        let cycle = self.cycle;
        let mut current_entry = current;
        current_entry.cycle = cycle;
        current_entry.position_in_cycle = 0;
        current_entry.cycle_len = len;
        current_entry.playlist_index = current_index;
        self.current = Some(current_entry);
        self.upcoming = upcoming_order
            .into_iter()
            .enumerate()
            .map(|(offset, (playlist_index, track))| QueuedTrack {
                track,
                cycle,
                position_in_cycle: offset + 1,
                cycle_len: len,
                playlist_index,
            })
            .collect();
        self.history.clear();
        QueueSyncReport {
            added,
            removed,
            remaining: self.upcoming.len(),
        }
    }

    fn indexed_tracks(&self) -> Vec<(usize, PlaylistTrack)> {
        self.tracks.iter().cloned().enumerate().collect()
    }

    fn occurrence_index(&self, entry: &QueuedTrack) -> Option<usize> {
        if self
            .tracks
            .get(entry.playlist_index)
            .is_some_and(|track| track.id == entry.track.id && track.uri == entry.track.uri)
        {
            return Some(entry.playlist_index);
        }
        self.tracks
            .iter()
            .position(|track| track.id == entry.track.id && track.uri == entry.track.uri)
    }

    fn refresh_playlist_indices(&mut self) {
        let mut used = vec![false; self.tracks.len()];
        let tracks = self.tracks.clone();
        let assign = |entry: &mut QueuedTrack, used: &mut [bool]| {
            if tracks
                .get(entry.playlist_index)
                .is_some_and(|track| track.id == entry.track.id && track.uri == entry.track.uri)
                && !used[entry.playlist_index]
            {
                used[entry.playlist_index] = true;
                return;
            }
            if let Some(index) = tracks.iter().enumerate().find_map(|(index, track)| {
                (!used[index] && track.id == entry.track.id && track.uri == entry.track.uri)
                    .then_some(index)
            }) {
                used[index] = true;
                entry.playlist_index = index;
            }
        };
        if let Some(current) = self.current.as_mut() {
            assign(current, &mut used);
        }
        for slot in &mut self.upcoming {
            assign(slot, &mut used);
        }
        for slot in &mut self.history {
            assign(slot, &mut used);
        }
    }

    fn start_cycle<R: Rng + ?Sized>(&mut self, rng: &mut R, last_played_uri: Option<String>) {
        let mut order = self.indexed_tracks();
        if self.shuffle {
            order.shuffle(rng);
            if order.len() > 1 {
                if let Some(last_uri) = last_played_uri.as_deref() {
                    if order[0].1.uri == last_uri {
                        if let Some(other) =
                            order.iter().position(|(_, track)| track.uri != last_uri)
                        {
                            order.swap(0, other);
                        }
                    }
                }
            }
        }
        self.install_upcoming_cycle(order);
    }

    fn install_upcoming_cycle(&mut self, order: Vec<(usize, PlaylistTrack)>) {
        self.cycle = self.cycle.saturating_add(1);
        let cycle = self.cycle;
        let len = order.len();
        self.upcoming = order
            .into_iter()
            .enumerate()
            .map(|(position, (playlist_index, track))| QueuedTrack {
                track,
                cycle,
                position_in_cycle: position,
                cycle_len: len,
                playlist_index,
            })
            .collect();
    }

    fn install_cycle(&mut self, order: Vec<(usize, PlaylistTrack)>) {
        self.cycle = self.cycle.saturating_add(1);
        let cycle = self.cycle;
        let len = order.len();
        let mut entries =
            order
                .into_iter()
                .enumerate()
                .map(|(position, (playlist_index, track))| QueuedTrack {
                    track,
                    cycle,
                    position_in_cycle: position,
                    cycle_len: len,
                    playlist_index,
                });
        self.current = entries.next();
        self.upcoming = entries.collect();
        self.history.clear();
    }

    fn last_played_uri(&self) -> Option<String> {
        self.current
            .as_ref()
            .or_else(|| self.history.last())
            .map(|entry| entry.track.uri.clone())
    }

    fn push_history(&mut self, entry: QueuedTrack) {
        self.history.push(entry);
        // Keep a full cycle's worth of back history. This is enough to step
        // back through the current cycle while bounding memory forever.
        let max_history = self.tracks.len().max(1);
        if self.history.len() > max_history {
            let excess = self.history.len() - max_history;
            self.history.drain(0..excess);
        }
    }
}

fn count_uris(tracks: &[PlaylistTrack]) -> HashMap<String, usize> {
    let mut counts = HashMap::with_capacity(tracks.len());
    for track in tracks {
        *counts.entry(track.uri.clone()).or_insert(0) += 1;
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{rngs::StdRng, SeedableRng};
    use std::collections::HashSet;

    fn track(id: &str) -> PlaylistTrack {
        PlaylistTrack {
            id: id.to_owned(),
            uri: format!("spotify:track:{id}"),
            title: format!("Title {id}"),
            artists: vec!["Artist".to_owned()],
            album: "Test Album".to_owned(),
            cover_url: None,
            duration_ms: 180_000,
            is_playable: Some(true),
        }
    }

    fn playlist() -> Vec<PlaylistTrack> {
        (0..12)
            .map(|index| track(&format!("track{index}")))
            .collect()
    }

    fn ids(entries: &[QueuedTrack]) -> Vec<String> {
        entries.iter().map(|entry| entry.track.id.clone()).collect()
    }

    #[test]
    fn first_cycle_is_a_shuffled_permutation_without_repeats() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(42);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);

        let first_cycle: Vec<QueuedTrack> = (0..tracks.len())
            .map(|_| queue.next(&mut rng).expect("track available"))
            .collect();
        let mut sorted = ids(&first_cycle);
        sorted.sort_unstable();
        let mut expected: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
        expected.sort_unstable();

        assert_eq!(sorted, expected, "every track must occur exactly once");
        let original: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
        assert_ne!(
            ids(&first_cycle),
            original,
            "the cycle should not be in playlist order"
        );
        assert!(first_cycle.iter().enumerate().all(|(position, entry)| {
            entry.cycle == 1
                && entry.position_in_cycle == position
                && entry.cycle_len == tracks.len()
        }));
    }

    #[test]
    fn cycles_continue_forever_without_repeating_a_position_and_without_same_track_at_boundary() {
        let tracks = playlist();
        let mut expected: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
        expected.sort_unstable();
        let mut rng = StdRng::seed_from_u64(7);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let mut previous_track: Option<String> = None;

        for cycle in 1..=20 {
            let mut seen = Vec::with_capacity(tracks.len());
            for position in 0..tracks.len() {
                let entry = queue.next(&mut rng).expect("track available");
                assert_eq!(entry.cycle, cycle);
                assert_eq!(entry.position_in_cycle, position);
                assert_eq!(entry.cycle_len, tracks.len());
                if position == 0 {
                    if let Some(previous) = &previous_track {
                        assert_ne!(
                            &entry.track.id, previous,
                            "a new cycle must not start with the last played track"
                        );
                    }
                }
                previous_track = Some(entry.track.id.clone());
                seen.push(entry.track.id);
            }
            seen.sort_unstable();
            assert_eq!(seen, expected, "cycle {cycle} must be a full permutation");
        }
    }

    #[test]
    fn previous_walks_back_and_next_replays_without_reshuffling() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(1234);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);

        let first = queue.next(&mut rng).unwrap();
        let second = queue.next(&mut rng).unwrap();
        let third = queue.next(&mut rng).unwrap();
        assert_eq!(queue.history_len(), 2);
        assert_eq!(queue.current().unwrap().track.id, third.track.id);

        let back_to_second = queue.previous().unwrap();
        assert_eq!(back_to_second.track.id, second.track.id);
        assert_eq!(queue.current().unwrap().track.id, second.track.id);
        assert_eq!(
            queue.upcoming_len(),
            tracks.len() - 2,
            "the current third track is put back in front of the remaining order"
        );

        let forward_to_third = queue.next(&mut rng).unwrap();
        assert_eq!(forward_to_third.track.id, third.track.id);
        assert_eq!(
            queue.upcoming_len(),
            tracks.len() - 3,
            "going back and forward must not lose or duplicate the cycle"
        );

        assert_eq!(queue.previous().unwrap().track.id, second.track.id);
        assert_eq!(queue.previous().unwrap().track.id, first.track.id);
        assert_eq!(
            queue.previous(),
            None,
            "at the start of history there is nowhere older to go"
        );
        assert_eq!(queue.current().unwrap().track.id, first.track.id);
    }

    #[test]
    fn one_track_or_only_identical_tracks_can_start_the_next_cycle() {
        let mut rng = StdRng::seed_from_u64(55);
        let mut one = ShuffledQueue::new(vec![track("solo")], &mut rng);
        for _ in 0..3 {
            assert_eq!(one.next(&mut rng).unwrap().track.id, "solo");
        }
        assert_eq!(one.cycle(), 3);

        let mut duplicates = ShuffledQueue::new(vec![track("same"), track("same")], &mut rng);
        for _ in 0..6 {
            assert_eq!(duplicates.next(&mut rng).unwrap().track.id, "same");
        }
        assert_eq!(duplicates.cycle(), 3);
    }

    #[test]
    fn duplicate_playlist_entries_occupy_separate_queue_positions() {
        let tracks = vec![track("a"), track("b"), track("a"), track("c")];
        let mut rng = StdRng::seed_from_u64(99);
        let mut queue = ShuffledQueue::new(tracks, &mut rng);

        let mut entries = Vec::new();
        for _ in 0..4 {
            entries.push(queue.next(&mut rng).unwrap());
        }
        assert_eq!(
            entries.iter().filter(|entry| entry.track.id == "a").count(),
            2
        );
        assert_eq!(entries.len(), 4);
        assert_eq!(queue.len(), 4);
    }

    #[test]
    fn an_empty_playlist_never_yields_tracks() {
        let mut rng = StdRng::seed_from_u64(1);
        let mut queue = ShuffledQueue::new(Vec::new(), &mut rng);
        assert!(queue.is_empty());
        assert_eq!(queue.cycle(), 0);
        assert!(queue.next(&mut rng).is_none());
        assert_eq!(queue.previous(), None);
    }

    #[test]
    fn peek_does_not_consume_or_reshuffle_the_next_track() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(4321);
        let mut queue = ShuffledQueue::new(tracks, &mut rng);
        let first = queue.next(&mut rng).unwrap();
        let peeked = queue.peek_next(&mut rng).unwrap().clone();
        assert_eq!(queue.current().unwrap().track.id, first.track.id);
        let moved = queue.next(&mut rng).unwrap();
        assert_eq!(moved.track.id, peeked.track.id);
    }

    #[test]
    fn one_pass_never_starts_a_second_cycle() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(99);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let first = queue.next(&mut rng).unwrap();
        assert_eq!(first.cycle, 1);
        while queue.peek_next_in_current_cycle().is_some() {
            assert_eq!(queue.next_in_current_cycle().unwrap().cycle, 1);
        }
        assert_eq!(queue.next_in_current_cycle(), None);
        assert_eq!(queue.cycle(), 1);
        assert_eq!(queue.current().unwrap().cycle, 1);
    }

    #[test]
    fn sync_inserts_new_tracks_at_random_places_while_preserving_existing_order() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(777);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let _current = queue.next(&mut rng).unwrap();
        let existing: Vec<String> = queue
            .upcoming
            .iter()
            .map(|slot| slot.track.id.clone())
            .collect();

        let mut updated = tracks.clone();
        updated.push(track("new-one"));
        updated.insert(2, track("new-two"));
        updated.push(track("new-one")); // duplicate additions must both appear
        let report = queue.sync_playlist(updated, &mut rng, false);
        assert_eq!(report.added, 3);
        assert_eq!(report.removed, 0);
        assert_eq!(report.remaining, existing.len() + 3);

        let merged: Vec<String> = queue
            .upcoming
            .iter()
            .map(|slot| slot.track.id.clone())
            .collect();
        let mut existing_iter = existing.iter().peekable();
        for id in &merged {
            if existing_iter.peek().copied() == Some(id) {
                existing_iter.next();
            }
        }
        assert!(
            existing_iter.next().is_none(),
            "existing upcoming order must remain an ordered subsequence"
        );
        assert_eq!(merged.iter().filter(|id| *id == "new-one").count(), 2);
        assert_eq!(merged.iter().filter(|id| *id == "new-two").count(), 1);
        assert_eq!(
            queue.current().unwrap().track.id,
            _current.track.id,
            "sync must not interrupt the current track"
        );
        assert_eq!(queue.history_len(), 0);
    }

    #[test]
    fn sync_protects_the_preloaded_next_and_removes_only_future_occurrences() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(2024);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let _first = queue.next(&mut rng).unwrap();
        let preloaded = queue.peek_next(&mut rng).unwrap().track.id.clone();
        let last_upcoming = queue.upcoming.back().unwrap().track.id.clone();

        let updated: Vec<PlaylistTrack> = tracks
            .into_iter()
            .filter(|track| track.id != preloaded && track.id != last_upcoming)
            .collect();
        let report = queue.sync_playlist(updated, &mut rng, true);
        assert_eq!(report.added, 0);
        assert_eq!(
            report.removed, 1,
            "only the unprotected removed track is dropped"
        );
        assert_eq!(queue.peek_next(&mut rng).unwrap().track.id, preloaded);
        assert!(queue
            .upcoming
            .iter()
            .all(|slot| slot.track.id != last_upcoming));
        assert_eq!(
            queue.current().unwrap().track.id,
            _first.track.id,
            "current track is never removed by sync"
        );
    }

    #[test]
    fn sync_keeps_protected_first_when_additions_are_also_inserted() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(8);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let _first = queue.next(&mut rng).unwrap();
        let preloaded = queue.peek_next(&mut rng).unwrap().track.id.clone();
        let mut updated = tracks;
        updated.push(track("added"));
        let report = queue.sync_playlist(updated, &mut rng, true);
        assert_eq!(report.added, 1);
        assert_eq!(report.remaining, 12);
        assert_eq!(
            queue.upcoming.front().unwrap().track.id,
            preloaded,
            "the track already queued in Soloist must stay first"
        );
    }

    #[test]
    fn sync_extends_the_current_cycle_for_new_tracks() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(31337);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let first = queue.next(&mut rng).unwrap();
        assert_eq!(first.cycle, 1);
        // Consume the rest of the cycle, then add a track while the last one is
        // still current. It must play before the cycle is reshuffled.
        while queue.peek_next_in_current_cycle().is_some() {
            queue.next_in_current_cycle().unwrap();
        }
        let mut updated = tracks;
        updated.push(track("late-arrival"));
        let report = queue.sync_playlist(updated, &mut rng, false);
        assert_eq!(report.added, 1);
        let next = queue
            .peek_next_in_current_cycle()
            .expect("late arrival belongs to the active cycle");
        assert_eq!(next.track.id, "late-arrival");
        assert_eq!(next.cycle, 1);
        assert_eq!(next.cycle_len, 13);
        assert_eq!(next.position_in_cycle, 12);
        assert_eq!(
            queue.next_in_current_cycle().unwrap().track.id,
            "late-arrival"
        );
        assert_eq!(queue.peek_next(&mut rng).unwrap().cycle, 2);
    }

    #[test]
    fn sync_handles_duplicate_occurrences_by_multiplicity() {
        let old = vec![track("a"), track("a"), track("b")];
        let mut rng = StdRng::seed_from_u64(10);
        let mut queue = ShuffledQueue::new(old, &mut rng);
        let _ = queue.next(&mut rng).unwrap();
        let new = vec![track("a"), track("b"), track("b"), track("c")];
        let report = queue.sync_playlist(new, &mut rng, false);
        assert_eq!(report.added, 2, "one extra b and one c");
        let remaining: HashSet<String> = queue
            .upcoming
            .iter()
            .map(|slot| slot.track.id.clone())
            .collect();
        assert!(remaining.contains("b"));
        assert!(remaining.contains("c"));
    }

    #[test]
    fn sync_with_only_reordering_leaves_the_remaining_order_untouched() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(55);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let _ = queue.next(&mut rng).unwrap();
        let before: Vec<String> = queue
            .upcoming
            .iter()
            .map(|slot| slot.track.id.clone())
            .collect();
        let mut reversed = tracks;
        reversed.reverse();
        let report = queue.sync_playlist(reversed, &mut rng, false);
        assert_eq!(report.added, 0);
        assert_eq!(report.removed, 0);
        let after: Vec<String> = queue
            .upcoming
            .iter()
            .map(|slot| slot.track.id.clone())
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn resume_at_uri_prepares_saved_track_without_losing_a_cycle_position() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(2468);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let original_order: Vec<String> = (0..tracks.len())
            .map(|_| queue.next(&mut rng).unwrap().track.id)
            .collect();
        // Start a fresh cycle, then resume the third track of its order.
        let mut fresh = ShuffledQueue::new(tracks.clone(), &mut rng);
        let order: Vec<String> = (0..tracks.len())
            .map(|_| fresh.next(&mut rng).unwrap().track.id)
            .collect();
        let mut resume = ShuffledQueue::new(tracks.clone(), &mut rng);
        assert!(resume.resume_at_uri(&format!("spotify:track:{}", order[2])));
        assert_eq!(resume.current().unwrap().track.id, order[2]);
        let mut played = Vec::new();
        while let Some(entry) = resume.next(&mut rng) {
            played.push(entry.track.id);
            if played.len() == tracks.len() - 1 {
                break;
            }
        }
        assert!(
            !played.contains(&order[2]),
            "the restored current track is not replayed in the same cycle"
        );
        let mut all = played;
        all.push(order[2].clone());
        all.sort_unstable();
        let mut expected: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
        expected.sort_unstable();
        assert_eq!(
            all, expected,
            "the resumed walk still visits every position once"
        );
        assert!(!resume.resume_at_uri("spotify:track:missing"));
        let _ = original_order;
    }

    #[test]
    fn ordered_mode_walks_playlist_order_and_wraps_naturally() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(77);
        let mut queue = ShuffledQueue::new_with_shuffle(tracks.clone(), &mut rng, false);
        assert!(!queue.shuffle_enabled());
        let first_cycle: Vec<String> = (0..tracks.len())
            .map(|_| queue.next(&mut rng).unwrap().track.id)
            .collect();
        let expected: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
        assert_eq!(first_cycle, expected);
        let wrapped = queue.next(&mut rng).unwrap();
        assert_eq!(wrapped.track.id, "track0");
        assert_eq!(wrapped.cycle, 2);
        assert_eq!(queue.previous().unwrap().track.id, "track11");
        assert_eq!(queue.next(&mut rng).unwrap().track.id, "track0");
    }

    #[test]
    fn ordered_resume_rotates_the_cycle_from_the_saved_track() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(11);
        let mut queue = ShuffledQueue::new_with_shuffle(tracks.clone(), &mut rng, false);
        assert_eq!(queue.next(&mut rng).unwrap().track.id, "track0");
        assert!(queue.resume_at_uri("spotify:track:track3"));
        assert_eq!(queue.current().unwrap().track.id, "track3");
        assert_eq!(queue.current().unwrap().position_in_cycle, 0);
        assert_eq!(queue.history_len(), 0);
        let mut ids = Vec::new();
        for _ in 0..tracks.len() - 1 {
            ids.push(queue.next(&mut rng).unwrap().track.id);
        }
        assert_eq!(
            ids,
            vec![
                "track4", "track5", "track6", "track7", "track8", "track9", "track10", "track11",
                "track0", "track1", "track2"
            ]
        );
    }

    #[test]
    fn toggling_shuffle_rebuilds_ordered_then_fresh_shuffled_queue() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(2026);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let current_id = queue.next(&mut rng).unwrap().track.id;
        let current_index = tracks
            .iter()
            .position(|track| track.id == current_id)
            .unwrap();
        let expected_ordered: Vec<String> = (0..tracks.len())
            .cycle()
            .skip(current_index + 1)
            .take(tracks.len() - 1)
            .map(|index| tracks[index].id.clone())
            .collect();

        queue.set_shuffle(false, &mut rng);
        assert!(!queue.shuffle_enabled());
        assert_eq!(queue.current().unwrap().track.id, current_id);
        let ordered: Vec<String> = queue
            .upcoming
            .iter()
            .map(|entry| entry.track.id.clone())
            .collect();
        assert_eq!(ordered, expected_ordered);

        queue.set_shuffle(true, &mut rng);
        assert!(queue.shuffle_enabled());
        assert_eq!(queue.current().unwrap().track.id, current_id);
        let first_shuffled: Vec<String> = queue
            .upcoming
            .iter()
            .map(|entry| entry.track.id.clone())
            .collect();
        let mut shuffled = first_shuffled.clone();
        assert_ne!(
            shuffled, expected_ordered,
            "enabling shuffle must rebuild the upcoming queue"
        );
        shuffled.sort_unstable();
        let mut expected_rest: Vec<String> = tracks
            .iter()
            .filter(|track| track.id != current_id)
            .map(|track| track.id.clone())
            .collect();
        expected_rest.sort_unstable();
        assert_eq!(shuffled, expected_rest);

        queue.set_shuffle(false, &mut rng);
        let ordered_again: Vec<String> = queue
            .upcoming
            .iter()
            .map(|entry| entry.track.id.clone())
            .collect();
        assert_eq!(ordered_again, expected_ordered);

        queue.set_shuffle(true, &mut rng);
        let second_shuffled: Vec<String> = queue
            .upcoming
            .iter()
            .map(|entry| entry.track.id.clone())
            .collect();
        let mut shuffled_again = second_shuffled.clone();
        assert_ne!(
            shuffled_again, expected_ordered,
            "each shuffle enable must rebuild the upcoming queue"
        );
        assert_ne!(
            second_shuffled, first_shuffled,
            "each shuffle enable must create a new random order"
        );
        shuffled_again.sort_unstable();
        assert_eq!(shuffled_again, expected_rest);
    }

    #[test]
    fn ordered_sync_inserts_new_track_in_playlist_position() {
        let tracks: Vec<PlaylistTrack> = ["a", "b", "c", "d"].into_iter().map(track).collect();
        let mut rng = StdRng::seed_from_u64(900);
        let mut queue = ShuffledQueue::new_with_shuffle(tracks.clone(), &mut rng, false);
        assert_eq!(queue.next(&mut rng).unwrap().track.id, "a");
        assert_eq!(queue.next(&mut rng).unwrap().track.id, "b");
        let mut new_listing = tracks.clone();
        new_listing.insert(3, track("new"));
        let report = queue.sync_playlist(new_listing, &mut rng, false);
        assert_eq!(report.added, 1);
        let upcoming: Vec<String> = queue
            .upcoming
            .iter()
            .map(|entry| entry.track.id.clone())
            .collect();
        assert_eq!(upcoming, vec!["c", "new", "d", "a"]);
        assert_eq!(queue.current().unwrap().track.id, "b");
    }

    #[test]
    fn ordered_previous_walks_playlist_order_and_wraps_forever() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(31);
        let mut queue = ShuffledQueue::new_with_shuffle(tracks.clone(), &mut rng, false);
        assert_eq!(queue.next(&mut rng).unwrap().track.id, "track0");
        for step in 1..=tracks.len() * 2 {
            let previous = queue.previous().unwrap();
            let expected = &tracks[(tracks.len() - (step % tracks.len())) % tracks.len()].id;
            assert_eq!(&previous.track.id, expected, "previous step {step}");
        }
        assert_eq!(queue.next(&mut rng).unwrap().track.id, "track1");
        assert_eq!(queue.previous().unwrap().track.id, "track0");
    }

    #[test]
    fn shuffle_previous_at_cycle_boundaries_uses_real_shuffle_history() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(867);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let first = queue.next(&mut rng).unwrap();
        assert!(
            queue.previous().is_none(),
            "the very first shuffled track has no earlier shuffled track; the engine restarts it"
        );
        assert_eq!(queue.current().unwrap().track.id, first.track.id);
        for _ in 1..tracks.len() {
            queue.next(&mut rng).unwrap();
        }
        let last_of_cycle_one = queue.current().unwrap().track.id.clone();
        let first_of_cycle_two = queue.next(&mut rng).unwrap();
        assert_eq!(first_of_cycle_two.cycle, 2);
        assert_eq!(
            queue.previous().unwrap().track.id,
            last_of_cycle_one,
            "Previous at the start of a later cycle goes to the previous cycle's last track"
        );
        assert_eq!(
            queue.next(&mut rng).unwrap().track.id,
            first_of_cycle_two.track.id
        );
    }

    #[test]
    fn disabling_shuffle_rebuilds_previous_from_playlist_not_old_shuffle_history() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(2027);
        let mut queue = ShuffledQueue::new(tracks.clone(), &mut rng);
        let _ = queue.next(&mut rng).unwrap();
        let _ = queue.next(&mut rng).unwrap();
        let current_id = queue.current().unwrap().track.id.clone();
        let index = tracks
            .iter()
            .position(|track| track.id == current_id)
            .unwrap();

        queue.set_shuffle(false, &mut rng);
        assert_eq!(queue.current().unwrap().track.id, current_id);
        assert_eq!(queue.history_len(), 0, "no shuffled back history survives");
        for step in 1..=tracks.len() + 1 {
            let previous = queue.previous().unwrap();
            let expected = tracks[(index + tracks.len() - (step % tracks.len())) % tracks.len()]
                .id
                .clone();
            assert_eq!(previous.track.id, expected, "playlist-previous step {step}");
        }
    }

    #[test]
    fn shuffle_toggle_on_starts_fresh_cycle_and_previous_restarts_current() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(404);
        let mut queue = ShuffledQueue::new_with_shuffle(tracks.clone(), &mut rng, false);
        let _ = queue.next(&mut rng).unwrap();
        let _ = queue.next(&mut rng).unwrap();
        let current_id = queue.current().unwrap().track.id.clone();
        queue.set_shuffle(true, &mut rng);
        assert_eq!(queue.current().unwrap().track.id, current_id);
        assert_eq!(queue.history_len(), 0);
        assert!(queue.previous().is_none());
        let rest: std::collections::HashSet<String> = queue
            .upcoming
            .iter()
            .map(|entry| entry.track.id.clone())
            .collect();
        assert_eq!(rest.len(), tracks.len() - 1);
        assert!(!rest.contains(&current_id));
    }

    #[test]
    fn playing_upcoming_rotates_shuffle_and_reanchors_ordered_navigation() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(733);
        let mut shuffled = ShuffledQueue::new(tracks.clone(), &mut rng);
        let old_current = shuffled.next(&mut rng).unwrap();
        let before: Vec<String> = shuffled
            .upcoming
            .iter()
            .map(|e| e.track.id.clone())
            .collect();
        let selected = shuffled.play_upcoming(3).unwrap();
        assert_eq!(selected.track.id, before[3]);
        let after: Vec<String> = shuffled
            .upcoming
            .iter()
            .map(|e| e.track.id.clone())
            .collect();
        let mut expected = before[4..].to_vec();
        expected.extend_from_slice(&before[..3]);
        assert_eq!(after, expected, "the selected track's followers stay next");
        assert_eq!(shuffled.previous().unwrap().track.id, old_current.track.id);

        let mut ordered = ShuffledQueue::new_with_shuffle(tracks.clone(), &mut rng, false);
        assert_eq!(ordered.next(&mut rng).unwrap().track.id, "track0");
        let selected = ordered.play_upcoming(3).unwrap();
        assert_eq!(selected.track.id, "track4");
        assert_eq!(ordered.current().unwrap().track.id, "track4");
        assert_eq!(ordered.next(&mut rng).unwrap().track.id, "track5");
        assert_eq!(ordered.previous().unwrap().track.id, "track4");
    }

    #[test]
    fn play_now_from_search_and_play_next_follow_mode_rules() {
        let tracks = playlist();
        let mut rng = StdRng::seed_from_u64(808);
        let mut ordered = ShuffledQueue::new_with_shuffle(tracks.clone(), &mut rng, false);
        let _ = ordered.next(&mut rng).unwrap();
        let selected = ordered
            .play_playlist_track("spotify:track:track6", &mut rng)
            .unwrap();
        assert_eq!(selected.track.id, "track6");
        assert_eq!(ordered.previous().unwrap().track.id, "track5");
        assert_eq!(ordered.next(&mut rng).unwrap().track.id, "track6");
        assert!(ordered.make_upcoming_next("spotify:track:track10"));
        assert_eq!(
            ordered.upcoming_entries().next().unwrap().track.id,
            "track10"
        );
        let len_before = ordered.upcoming_len();
        assert!(ordered.make_upcoming_next("spotify:track:track2"));
        assert_eq!(
            ordered.upcoming_len(),
            len_before,
            "existing future occurrence is moved"
        );
        assert_eq!(
            ordered.upcoming_entries().next().unwrap().track.id,
            "track2"
        );
        assert!(!ordered.make_upcoming_next("spotify:track:track6"));

        let mut shuffled = ShuffledQueue::new(tracks.clone(), &mut rng);
        let first_shuffled = shuffled.next(&mut rng).unwrap();
        let _ = shuffled.next(&mut rng).unwrap();
        let len_before = shuffled.upcoming_len();
        assert!(
            shuffled.make_upcoming_next(&first_shuffled.track.uri),
            "an already-played track can be inserted as a manual next occurrence"
        );
        assert_eq!(shuffled.upcoming_len(), len_before + 1);
        assert_eq!(
            shuffled.upcoming_entries().next().unwrap().track.uri,
            first_shuffled.track.uri
        );
        let upcoming_second = shuffled
            .upcoming_entries()
            .nth(1)
            .unwrap()
            .track
            .uri
            .clone();
        let selected = shuffled
            .play_playlist_track(&upcoming_second, &mut rng)
            .unwrap();
        assert_eq!(selected.track.uri, upcoming_second);
        assert_eq!(shuffled.current().unwrap().track.uri, upcoming_second);
    }

    #[test]
    fn ordered_navigation_uses_the_current_duplicate_occurrence() {
        let tracks = vec![track("a"), track("b"), track("a"), track("c")];
        let mut rng = StdRng::seed_from_u64(19);
        let mut queue = ShuffledQueue::new_with_shuffle(tracks, &mut rng, false);
        assert_eq!(queue.next(&mut rng).unwrap().playlist_index, 0);
        assert_eq!(queue.next(&mut rng).unwrap().playlist_index, 1);
        let second_a = queue.next(&mut rng).unwrap();
        assert_eq!(second_a.track.id, "a");
        assert_eq!(second_a.playlist_index, 2);
        let previous = queue.previous().unwrap();
        assert_eq!(previous.track.id, "b");
        assert_eq!(previous.playlist_index, 1);

        let mut queue = ShuffledQueue::new_with_shuffle(
            vec![track("a"), track("b"), track("a"), track("c")],
            &mut rng,
            false,
        );
        let _ = queue.next(&mut rng).unwrap();
        let upcoming_second_a = queue
            .upcoming_entries()
            .position(|entry| entry.playlist_index == 2)
            .unwrap();
        let selected = queue.play_upcoming(upcoming_second_a).unwrap();
        assert_eq!(selected.playlist_index, 2);
        assert_eq!(queue.previous().unwrap().track.id, "b");
        assert_eq!(queue.current().unwrap().playlist_index, 1);

        queue.set_shuffle(true, &mut rng);
        assert_eq!(queue.current().unwrap().playlist_index, 1);
        queue.set_shuffle(false, &mut rng);
        assert_eq!(queue.current().unwrap().playlist_index, 1);
        assert_eq!(
            queue.upcoming_entries().next().unwrap().playlist_index,
            2,
            "ordered rest starts after the current duplicate occurrence"
        );
    }
}
