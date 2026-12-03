### Added

- A 1 Mbps quality for watch party guests, in their own quality menu and as Auto's lowest step
  for them.

### Fixed

- Watch parties keep what each viewer pressed. A play pressed just after someone else's no
  longer pauses the party, two seeks close together no longer stop it, and a pause followed
  quickly by play (or a seek then play) is no longer lost, leaving one viewer playing alone.
  A player left playing while the party is paused, or paused while it plays, is put back in
  step within two seconds.
- Opening a watch party's video where you had left off in it before no longer moves the party
  to that place, and pressing play in a paused party plays from where it paused.
- A watch party's Skip filler holds for every next episode, not only the first.
- A guest whose connection drops for a while loads the video again by itself once it's back,
  and "This video can't play" goes away once the video plays. A direct stream cut off by the
  network says the connection was lost rather than that the browser can't play it.
- A watch party that ends while a viewer is offline is said once they're back: a guest sees
  that it ended, and a household member's Together panel lets it go.
- A viewer whose connection is too slow for their stream now has Auto lower it while the party
  waits for them. Once one viewer's stalls have held the party three times in two minutes, it
  plays on without waiting for them; their picture says their connection is behind and their
  player catches up by jumping to the party, until it has gone two minutes without stalling.
- Changing a guest's quality or audio, or reloading the page, no longer pauses everyone for a
  countdown when the player is ready again within a few seconds.
- A party stopped at the end of the video says "The end" rather than who paused it, and a
  guest's subtitles menu shows the subtitles still on after a quality change.
- Skip intro (or any seek) while a watch party waits for someone, as it does just after moving
  on to the next episode, plays on from there instead of leaving the party paused for good; a
  pause then still pauses it.
- A host going back before the credits takes back the next episode's countdown, so the others'
  cards don't count down to a next episode that isn't coming.
- A video whose seek never finishes (its player left suspended after the tab was frozen in the
  background) asks again, then loads again, instead of loading for good.
- A watch party no longer pauses for everyone when one viewer's browser pauses their video by
  itself: a muted video in a background tab, or a tab the browser froze.
- A guest's player taken off the page (another invite link opened in the same tab) no longer
  pauses the party as it goes.
- A player loading its video again (after a decode error, a stuck seek, another quality) no
  longer sends the pause a new source makes to the party.
- A page that couldn't load because the connection dropped (the next episode's player, as a
  watch party moved on, say) loads by itself once the connection is back, instead of staying
  on the error; a party's host stuck there had left everyone at the end of the episode.
- Someone seeking to the very end while the next episode counts down no longer stops the
  countdown: the host's player, stopped at the end, counts on and the party moves on.
- Someone pressing Skip credits (or seeking) just as the host's player moves the party on to the
  next episode no longer takes the host back to the episode before, leaving everyone at its end.
- A seek or pause made on an episode just as the party moved on to the next one is no longer
  applied to the next one (which a guest's seek to the end had sent to its end).
