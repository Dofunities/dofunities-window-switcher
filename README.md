# Dofunities - Gestionnaire de fenêtres

Dofunities détecte les fenêtres Dofus ouvertes sur Windows et macOS et permet
de passer de l’une à l’autre avec des raccourcis. Il ne simule ni clics ni
frappes et ne lit pas la mémoire du jeu.

## Installation

### Windows

Téléchargez `dofunities-windows-x86_64.exe` depuis la
[dernière version publiée](https://github.com/thomas-coichot/dofunities-window-switcher/releases/latest)
une fois celle-ci disponible, puis lancez-le. Aucun programme d'installation
n'est nécessaire.

L'exécutable n'est pas signé : Windows SmartScreen peut afficher un
avertissement. Avant de l'ouvrir, vérifiez que le téléchargement provient bien
du dépôt officiel.

### Compiler depuis le code source

Installez [Rust](https://rustup.rs/), puis les outils de compilation C++ de
Visual Studio sur Windows ou les outils Xcode (`xcode-select --install`) sur
macOS. Depuis le dossier du projet :

```powershell
cargo build --release --locked
.\target\release\dofunities.exe
```

Sur macOS, lancez plutôt `./target/release/dofunities`. Autorisez le terminal
ou l’application dans **Réglages Système → Confidentialité et sécurité →
Accessibilité**. Si les raccourcis ne fonctionnent pas, vérifiez également
**Surveillance de l’entrée**.

## Utilisation

Les fenêtres sont détectées automatiquement. Glissez-déposez-les pour modifier
leur ordre et les numéros associés aux raccourcis.

Au premier lancement, les raccourcis sont en pause. Cliquez sur **Activer les
raccourcis** pour les utiliser.

Cliquez sur une case pour affecter une touche, un bouton de souris ou la
molette, avec ou sans modificateur, puis cliquez sur **Enregistrer**.
**Mettre en pause** libère les raccourcis sans arrêter la détection. Évitez
d’affecter une lettre ou le clic gauche seuls : les entrées assignées sont
interceptées et ne parviennent plus au jeu. Sur Windows, les raccourcis ne
changent pas de fenêtre lorsque l’interface de Dofunities est au premier plan.

Sur Windows, fermer la fenêtre conserve l’application active dans la zone de
notification. Cliquez sur son icône pour la rouvrir ; son menu contextuel
permet de la quitter complètement. Windows décide si l’icône apparaît parmi
les icônes cachées.

| Action | Raccourci par défaut |
|---|---|
| Fenêtre suivante | `Ctrl+Alt+→` |
| Fenêtre précédente | `Ctrl+Alt+←` |
| Chef du groupe | Aucun |
| Fenêtre 1 à 8 | Aucun |

Sélectionnez un personnage dans **Chef**, puis enregistrez pour lui associer
l’action **Chef du groupe**. S’il est absent, la première fenêtre disponible
est utilisée.

**Copier les invitations** copie les commandes destinées aux autres personnages
et active la fenêtre du chef. Ouvrez son tchat, collez avec **Ctrl+V**
(**Cmd+V** sur Mac), puis envoyez. Si l’activation échoue, sélectionnez
manuellement la fenêtre du chef. Si un nom est introuvable, le presse-papiers
n’est pas remplacé.

## Mises à jour

Au démarrage, l’interface recherche les versions stables sur GitHub.
Lorsqu’une mise à jour est disponible, cliquez sur son icône dans la barre
supérieure pour la télécharger et l’installer, puis relancez l’application.
La configuration est conservée.

Les binaires ne sont pas signés et peuvent déclencher un avertissement de
sécurité. Sur macOS, rendez le fichier téléchargé exécutable avec
`chmod +x ./dofunities-macos-aarch64` (ou `dofunities-macos-x86_64` sur Intel).

Pour publier une version, lancez le workflow **Create version** sur la branche
par défaut dans GitHub Actions et choisissez `patch`, `minor` ou `major`. Après
la CI, il met à jour `Cargo.toml` et `Cargo.lock`, crée un commit et un tag,
puis lance le workflow de publication des exécutables Windows et macOS.
Le workflow doit pouvoir pousser sur la branche par défaut : ses permissions et
les éventuelles règles de protection de branche doivent l'autoriser.
En cas d'échec de la publication après création du tag, relancez les jobs en
échec du même workflow plutôt que de créer une nouvelle version.

Il reste possible de publier manuellement en mettant à jour les deux fichiers
de version et en poussant le tag correspondant, par exemple `v0.1.1`.

La CI GitHub vérifie le formatage, Clippy, les tests et la compilation de
production sur Windows à chaque push et pull request. Elle ne publie pas de
version.

## Configuration avancée

- `--list` affiche les fenêtres détectées ; `--run` lance la bascule sans
  interface graphique. Ces modes ne recherchent pas de mise à jour.
- La configuration utilise le fichier indiqué en argument ou, sinon,
  `shortcuts.toml` dans le dossier courant s’il existe. Ce fichier local est
  ignoré par Git et ne doit pas contenir les paramètres à publier. À défaut,
  elle utilise
  le fichier du dossier de configuration utilisateur `Dofus Window Switcher`,
  créé au premier enregistrement si nécessaire.
- Dans `[bindings]`, `next`, `previous`, `leader` et `slots` définissent les
  raccourcis. Les anciennes sections `[keyboard]` et `[mouse]` restent
  compatibles. Une entrée vide dans `slots` laisse le numéro correspondant
  sans raccourci.
- Sur Windows, `executables` définit les noms de processus à détecter. Sur
  macOS, `macos_apps` accepte les noms d’application, identifiants de bundle
  et noms d’exécutable.

## Crédits

L’interface utilise les [Material Symbols](https://fonts.google.com/icons) de
Google (Copyright 2024 Google LLC, [Apache 2.0](LICENSE-material-symbols)), via
[`egui_material_icons`](https://crates.io/crates/egui_material_icons)
([MIT](LICENSE-egui-material-icons)).
