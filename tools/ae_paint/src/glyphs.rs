//! The glyph picker's pages: CP437 (what REXPaint and classic ANSI art
//! hold), lines, blocks and shapes, braille, and symbols.

use aengine::core::cp437;

/// Each page's name and its tab's glyph.
pub const PAGES: [(&str, char); 5] =
    [("cp437", '☺'), ("lines", '┼'), ("blocks", '▚'), ("braille", '⣿'), ("symbols", '★')];

const LINES: &str = "─│┌┐└┘├┤┬┴┼╴╵╶╷╌\
━┃┏┓┗┛┣┫┳┻╋╸╹╺╻╍\
═║╔╗╚╝╠╣╦╩╬╒╕╘╛╞\
╭╮╰╯╱╲╳┄┅┆┇┈┉┊┋╡\
┍┑┕┙┝┥┯┷┿╼╽╾╿╎╏╪\
╓╖╙╜╟╢╥╨╫┎┒┖┚┠┨┰\
┸╀╁╂╃╄╅╆╇╈╉╊┞┟┡┢\
┦┧┩┪┭┮┱┲┵┶┹┺┽┾╅╆";

const BLOCKS: &str = "█▓▒░▀▄▌▐▖▗▘▝▙▛▜▟\
▚▞▁▂▃▄▅▆▇▔▏▎▍▌▋▊\
▉▕■□▪▫▬▭▮▯▰▱▲△▴▵\
▶▷▸▹►▻▼▽▾▿◀◁◂◃◄◅\
◆◇◈◉◊○◌◍◎●◐◑◒◓◔◕\
◖◗◘◙◚◛◜◝◞◟◠◡◢◣◤◥\
◦◧◨◩◪◫◬◭◮◯◰◱◲◳◴◵";

const SYMBOLS: &str = "←↑→↓↔↕↖↗↘↙⇐⇑⇒⇓⇔⇕\
★☆✦✧✶✷✸✹✺✻✼❄❅❆✱✲\
♠♣♥♦♤♧♡♢♪♫☼☀☁☂☃☄\
☺☻♀♂⚑⚐⚔⚒⚓⚡⚘⚙⚠☠☢☣\
∙·•°˚∘∗∞≈≠≤≥±×÷√\
πΣΩαβγδθλμφψ∆∇∂∫\
¤¢£¥€§¶†‡‰‹›«»¿¡\
⌂⌐¬½¼⌠⌡⎺⎻⎼⎽⌒⌓⌘⌥⏏";

/// The glyphs of page `i` (16 a row).
pub fn page(i: usize) -> Vec<char> {
    match i % PAGES.len() {
        0 => {
            // (CP437 0 is a blank; show it as a space.)
            let mut t = cp437::TABLE.to_vec();
            t[0] = ' ';
            t
        }
        1 => LINES.chars().collect(),
        2 => BLOCKS.chars().collect(),
        3 => (0x2800..=0x28FF).filter_map(char::from_u32).collect(),
        _ => SYMBOLS.chars().collect(),
    }
}
