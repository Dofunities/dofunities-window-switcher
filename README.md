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

## Crédits

L’interface utilise les [Material Symbols](https://fonts.google.com/icons) de
Google (Copyright 2024 Google LLC, [Apache 2.0](LICENSE-material-symbols)), via
[`egui_material_icons`](https://crates.io/crates/egui_material_icons)
([MIT](LICENSE-egui-material-icons)).
