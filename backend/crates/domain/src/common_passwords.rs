//! Passwords anybody would try first, though long enough: a common word with
//! digits around it, one pattern repeated, a run of the keyboard or the
//! alphabet. Checked here, without asking an outside service.

/// The words most used in leaked passwords, in English and French, and those
/// this product suggests by itself. Compared with the letters of a password.
const WORDS: &[&str] = &[
    "abc",
    "abcd",
    "abcdef",
    "admin",
    "administrateur",
    "administrator",
    "amour",
    "azerty",
    "azertyuiop",
    "baseball",
    "bienvenue",
    "bonjour",
    "changeme",
    "changezmoi",
    "chocolat",
    "chouchou",
    "company",
    "computer",
    "doudou",
    "dragon",
    "football",
    "iloveyou",
    "jesuis",
    "jetaime",
    "jetaimemonamour",
    "letmein",
    "liverpool",
    "login",
    "loulou",
    "marseille",
    "master",
    "michael",
    "monkey",
    "monmotdepasse",
    "motdepasse",
    "mylittlebig",
    "mylittlebigprojectplanner",
    "mlbpp",
    "mypassword",
    "ordinateur",
    "pass",
    "passe",
    "password",
    "passwords",
    "princess",
    "princesse",
    "project",
    "projectplanner",
    "projet",
    "qwerty",
    "qwertyuiop",
    "qwertz",
    "qwertzuiop",
    "root",
    "secret",
    "soleil",
    "starwars",
    "sunshine",
    "superman",
    "superadmin",
    "test",
    "trustno",
    "user",
    "utilisateur",
    "vacances",
    "welcome",
    "wordpass",
];

/// Rows of the keyboards and sequences people type in a row.
const RUNS: &[&str] = &[
    "abcdefghijklmnopqrstuvwxyz",
    "01234567890123456789",
    "azertyuiopqsdfghjklmwxcvbn",
    "qwertyuiopasdfghjklzxcvbnm",
    "qwertzuiopasdfghjklyxcvbnm",
];

/// Fewest different characters in a password.
const MIN_DISTINCT: usize = 5;

/// Whether `password` is one of the first guesses for the account of `email`.
pub fn is_common(password: &str, email: &str) -> bool {
    let password = password.trim().to_lowercase();
    let chars: Vec<char> = password.chars().collect();
    let mut distinct = chars.clone();
    distinct.sort_unstable();
    distinct.dedup();
    if distinct.len() < MIN_DISTINCT || repeats(&chars) || is_run(&password) {
        return true;
    }
    let word = letters(&password);
    let local = email.split('@').next().unwrap_or_default().to_lowercase();
    WORDS.contains(&word.as_str()) || (!word.is_empty() && word == letters(&local))
}

/// One pattern written several times, the last one maybe cut short.
fn repeats(chars: &[char]) -> bool {
    (1..=chars.len() / 2).any(|unit| chars.iter().skip(unit).zip(chars).all(|(a, b)| a == b))
}

/// A stretch of a keyboard row, of the alphabet or of the digits, either way.
fn is_run(password: &str) -> bool {
    let reversed: String = password.chars().rev().collect();
    RUNS.iter()
        .any(|run| run.contains(password) || run.contains(&reversed))
}

/// The word of a password: what surrounds it left out (`2026Password!`), its
/// usual substitutions undone (`p@ssw0rd`), its separators removed.
fn letters(password: &str) -> String {
    password
        .trim_matches(|c: char| !c.is_alphabetic())
        .chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | '!' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            '7' => 't',
            other => other,
        })
        .filter(|c| c.is_alphabetic())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_guesses_are_recognized() {
        for password in [
            "Password2026!",
            "2026-P@ssw0rd-2026",
            "MotDePasse123",
            "mot de passe 1",
            "azertyuiop123",
            "passwordpassword",
            "abcabcabcabc",
            "aaaaaaaaaaaa",
            "121212121212",
            "123456789012",
            "210987654321",
            "azertyuiopqsd",
            "MyLittleBigProjectPlanner1",
            "Lucas.Bernard2026",
        ] {
            assert!(is_common(password, "lucas.bernard@acme.example"), "{password}");
        }
    }

    #[test]
    fn passphrases_are_not() {
        for password in [
            "correct horse battery staple",
            "a much longer passphrase",
            "Ma grand-mère collectionne 12 théières",
            "xK9#mQ2$vL7&",
            "password of my dreams",
        ] {
            assert!(!is_common(password, "lucas.bernard@acme.example"), "{password}");
        }
    }
}
