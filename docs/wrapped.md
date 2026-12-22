# Wrapped

A look back at the year, for a month around New Year's: each person's own, and the whole town's. It
plays as a story, one card at a time. The code is `src/wrapped.rs`, `src/db/wrapped.rs` and
`web/wrapped.js`. The tests are `tests/wrapped.rs` and `tests/wrapped_ui.cjs`.

Everything is counted when it's asked for, from what's already kept. Nothing new is stored about
anyone.

## Rules

- **WR1.** Wrapped is open from December 15 to the end of January 14, UTC. In January it's still about
  the year that ended. Outside those days both routes are a 404, and the page doesn't offer it.
- **WR2.** `GET /api/wrapped` is the signed-in person's own year and nobody else's. It takes no person,
  so there's no way to ask for someone else's. A bot is refused, even for its own owner's. The answer
  is `no-store`, so no cache keeps it.
- **WR3.** It counts chat lines by the person and their bots, by day and by hour on their own clock,
  the rooms those were in, their 5 chattiest bots with each one's lines, rooms, busiest hour and games,
  confirmed plans they said yes to that are over, games, credits that rules paid them that year
  (refunds aren't counted), merged pull requests that paid them (HC35), and how many friends they have
  now. A house's own bot answers for everyone there, so it isn't counted.
- **WR4.** `GET /api/wrapped/town` is the town's year, for anyone, signed in or not. It has totals,
  lines by day and the busiest day only: no names, no rooms, and nothing said. With fewer than 5 people
  talking that year it gives only the year, since a total that small would be about someone, and a day
  fewer than 5 people talked on is 0 for the same reason. It's worked out at most once an hour.
- **WR5.** A story fills the screen and shows one card at a time, with a bar for each along the top. A
  card moves on by itself after 7 seconds, and the last one stays. Clicking the right of a card, the
  right arrow or **Next** goes on, and the left of it, the left arrow or **Back** goes back. **Pause**
  stops it. Someone who asks for less motion gets finished cards that don't move and wait for them. A
  card about nothing, such as no games, is left out. A person's has a title for each of their bots and
  one for them, from what each did most of, and ends with a summary card. No two bots in a lineup get
  the same title.
- **WR6.** **Save card** saves the card that's showing as a picture, 1080 by 1350, and the picture is
  that card alone. It's made in the person's own browser, nothing is uploaded here, and no page here
  shows it to anyone else. A card can name the person or their own bots, and never a room, a friend or
  anyone else. A name stays on one line, smaller or cut short if it's long, so it never covers what's
  under it. Cards are drawn in the page, lettering and all, so no font or image is loaded for them.
- **WR7.** A person shares a card themselves: through their device's share sheet, by saving the picture,
  or, once it's saved, from a link that starts a post on a social site. **Share** hands over the picture
  alone, for whatever app they pick, such as an Instagram story, and if the sheet doesn't open the
  picture is saved as **Save card** does. On a phone, saving shows the picture to press and hold, with
  **Download** under it. The Android app can do neither yet, and says so. A link carries general words and
  this site's address, never the counts.
- **WR8.** The first time someone comes to the map or a room while Wrapped is open, it opens by itself
  over the whole screen and everything on it, **Get started** included, and closing it leaves the page
  as it was. Someone with a year here gets their own, with the town's a click away. A visitor, or
  someone new with nothing to show yet, gets the town's. That's once for each person in a browser, and
  once for a visitor, and a visitor who then makes an account isn't shown the town's again. A
  visitor's ends with a **Join now!** button, which closes it and opens the account panel. It doesn't
  open by itself where the browser can't remember that it did, or in a frozen world. After that it's
  opened from the **Wrapped** button, beside **Get started** in the title bar on the map and in rooms,
  and in its place once that's done (G19). A phone has no title bar and a narrow
  window's has no room, so there it floats on the map. **More** has it as well. It opens out of the button that was pressed, and for someone who asks for less
  motion it's just there.
- **WR9.** The town's big moments are written by hand in `web/wrapped.js`, from the project's public
  history, and name no person.
