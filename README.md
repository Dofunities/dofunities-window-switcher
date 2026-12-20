# Dofunities - Gestionnaire de fenêtres

Dofunities détecte les fenêtres Dofus ouvertes sur Windows et macOS et permet
de passer de l’une à l’autre avec des raccourcis. Il ne simule ni clics ni
frappes et ne lit pas la mémoire du jeu.

## Installation

### Windows

Téléchargez `dofunities-windows-x86_64-setup.exe` depuis la
[dernière version publiée](https://github.com/Dofunities/dofunities-window-switcher/releases/latest)
une fois celle-ci disponible, puis suivez l'assistant d'installation. L'application
apparaît dans le menu Démarrer et peut être désinstallée dans les paramètres
Windows. Quittez-la depuis la zone de notification avant de la réinstaller ou
de la désinstaller. Les réglages personnels sont conservés à la désinstallation.

L'exécutable n'est pas signé : Windows SmartScreen peut afficher un
avertissement. Avant de l'ouvrir, vérifiez que le téléchargement provient bien
du dépôt officiel.

### macOS

Depuis la même page, téléchargez `dofunities-macos-aarch64.dmg` pour un Mac
Apple Silicon ou `dofunities-macos-x86_64.dmg` pour un Mac Intel. Ouvrez le
fichier téléchargé et glissez **Dofunities** dans **Applications**, puis lancez
l'application depuis ce dossier. Autorisez Dofunities dans **Réglages Système →
Confidentialité et sécurité → Accessibilité** ; si nécessaire, autorisez aussi
**Surveillance de l’entrée**.

L'application n'est actuellement ni signée par un développeur identifié ni
notariée par Apple : macOS peut bloquer son ouverture. Après avoir vérifié sa
provenance, consultez **Confidentialité et sécurité** dans les réglages système
pour autoriser son ouverture. Une validation supplémentaire peut être demandée
après une mise à jour.

Les fichiers sans installateur restent disponibles pour les mises à jour
intégrées et l'utilisation portable.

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
leur ordre et les numéros associés aux raccourcis. Sous Windows, les fenêtres
Dofus sont aussi empilées dans cet ordre (premier plan / Alt+Tab), sans changer
le focus.

Au premier lancement, les raccourcis sont en pause. Cliquez sur **Activer les
raccourcis** pour les utiliser.

Cliquez sur une case pour affecter une touche, un bouton de souris ou la
molette, avec ou sans modificateur, puis cliquez sur **Enregistrer**.
**Mettre en pause** libère les raccourcis sans arrêter la détection. Évitez
d’affecter une lettre ou le clic gauche seuls : les entrées assignées sont
interceptées et ne parviennent plus au jeu. Sur Windows, les raccourcis ne
changent pas de fenêtre lorsque l’interface de Dofunities est au premier plan.

En fermant la fenêtre du gestionnaire, choisissez de le réduire, de le quitter
seul ou de demander également la fermeture des fenêtres Dofus. Cette dernière
option ne force pas la fermeture : les clients peuvent demander confirmation.
Pour rouvrir le gestionnaire réduit, cliquez sur son icône dans la zone de
notification Windows ou dans la barre des menus macOS. Son menu contextuel
permet également de le quitter. Windows décide si l’icône apparaît parmi les
icônes cachées ; un nouveau lancement réaffiche l’application déjà ouverte.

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

Les polices [Inter](https://fonts.google.com/specimen/Inter) (Copyright 2020
The Inter Project Authors, [OFL 1.1](LICENSE-inter)) et
[Manrope](https://fonts.google.com/specimen/Manrope) (Copyright 2018 The
Manrope Project Authors, [OFL 1.1](LICENSE-manrope)) sont intégrées à
l’application.
