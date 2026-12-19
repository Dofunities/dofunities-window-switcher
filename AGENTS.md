# Instructions de Développement : Gestionnaire de Fenêtres (Rust)

Ce fichier définit les règles d'architecture, les bonnes pratiques Rust et le protocole d'utilisation des skills `actionbook/rust-skills` pour GitHub Copilot dans le cadre de ce projet.

---

## 1. Intégration de `actionbook/rust-skills` (Protocole Obligatoire)

Ce projet intègre les skills **`actionbook/rust-skills`**. Avant de proposer du code, une architecture ou une correction, tu **dois** respecter le workflow suivant :

1. **Routage systématique (`rust-router`)** : Pour toute question liée à Rust, aux crates, aux erreurs de compilation (`E0XXX`) ou à l'architecture, invoque toujours `rust-router` en premier afin d'identifier les skills spécialisés pertinents.
2. **Modèle de Méta-Cognition en 3 couches** : Ne donne jamais de réponse superficielle. Raisonne systématiquement dans cet ordre :
   - **Couche 3 — Contraintes du Domaine (POURQUOI)** : Exigences d'un gestionnaire de fenêtres (latence minimale, zéro crash/panic, déterminisme des layouts, sécurité FFI avec le serveur d'affichage).
   - **Couche 2 — Choix de Conception (QUOI)** : Patterns architecturaux adaptés (Machine à états, boucle d'événements non-bloquante, gestion explicite du cycle de vie des surfaces/fenêtres).
   - **Couche 1 — Mécaniques Rust (COMMENT)** : Ownership, lifetimes, traits, gestion d'erreurs idiomatique.
3. **Skills clés à mobiliser pour ce projet** :
   - `coding-guidelines` : Conventions de style et idiomes Rust.
   - `unsafe-checker` : **Obligatoire** avant d'écrire ou de modifier tout bloc `unsafe` (notamment pour la FFI C / Wayland / X11).
   - `m01-ownership` & `m12-lifecycle` : Gestion stricte des ressources graphiques et RAII (`Drop`).
   - `m13-domain-error` : Modélisation propre des erreurs métier.
   - `m15-anti-pattern` : Détection et évitement des anti-patterns Rust.
   - `rust-learner` : Vérification des versions récentes de Rust et des API des crates du projet (plutôt que de se fier à des connaissances obsolètes).
4. **Skills dynamiques** : Utilise les skills générés à partir du `Cargo.toml` (via `/sync-crate-skills`) pour respecter les API exactes des dépendances du gestionnaire (ex. `smithay`, `wayland-rs`, `x11rb`, `calloop`, etc.).

---

## 2. Contraintes du Domaine : Gestionnaire de Fenêtres (WM)

Un gestionnaire de fenêtres est un composant système critique. Un plantage ferme la session utilisateur.

### Règle d'or : Zéro Panic en Production
- **Interdiction absolue** d'utiliser `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, ou `unimplemented!()` dans le code de production (autorisé uniquement dans les tests unitaires/d'intégration).
- Toute erreur provenant d'un client (fenêtre malveillante ou buggée), du protocole (Wayland/X11) ou de la configuration doit être gérée gracieusement (log + déconnexion du client ou repli sur un état sain), **jamais** en faisant planter le WM.

### Performance & Boucle d'Événements (Event Loop)
- La boucle d'événements principale (entrée clavier/souris, rendu, événements serveur) doit rester **strictement non-bloquante**.
- Aucune opération I/O lourde (lecture disque, parsing complexe, appels réseau, spawn de processus synchrone) ne doit s'exécuter sur le thread principal du compositeur/WM.
- Privilégie les structures de données cache-friendly et évite les allocations mémoire inutiles dans les chemins critiques (ex. gestion du mouvement de la souris, recalcul des layouts, boucle de rendu).

### Séparation des Responsabilités (Architecture)
Maintiens une séparation stricte entre :
- **Core / State (Pur Rust)** : Arbre des fenêtres, workspaces, règles de tiling/floating, géométrie, focus. Ce module doit être indépendant du backend (Wayland/X11) et entièrement testable unitairement.
- **Backend / Protocole** : Traduction des événements système (X11/Wayland, DRM/KMS, libinput) en actions compréhensibles par le Core, et application de l'état du Core vers le serveur d'affichage.
- **IPC & Configuration** : Parsing de la configuration (avec rechargement à chaud sécurisé) et interface de commande externe (socket Unix, etc.).

---

## 3. Bonnes Pratiques Rust & Standards du Projet

### Configuration `Cargo.toml` et Lints
Le projet cible l'édition Rust la plus récente (**Edition 2024**). Les lints suivants doivent être respectés en permanence :

```toml
[lints.rust]
unsafe_code = "warn"
missing_debug_implementations = "warn"

[lints.clippy]
all = "warn"
pedantic = "warn"
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
```

### Gestion des Erreurs
- Utilise **`thiserror`** pour définir des enums d'erreurs typés et explicites dans les modules/bibliothèques internes.
- Utilise **`anyhow`** (ou `eyre`) uniquement à la frontière applicative (`main.rs`, CLI, commandes IPC).
- Privilégie le logging structuré avec la crate **`tracing`** (`error!`, `warn!`, `info!`, `debug!`, `trace!`) plutôt que `println!` ou `eprintln!`.

### Sécurité `unsafe` et FFI
- N'utilise `unsafe` que lorsque c'est strictement inévitable (bindings C, DRM, appels système bas niveau).
- **Invoque systématiquement le skill `unsafe-checker`** pour auditer le code.
- Encapsule toujours le code `unsafe` dans des abstractions sûres (RAII) qui garantissent la libération des ressources via `Drop`.
- Chaque bloc `unsafe` doit impérativement être précédé d'un commentaire `// SAFETY: ...` expliquant précisément quels invariants sont garantis.

### Typage Fort & Modélisation
- Utilise le **Newtype Pattern** pour éviter les confusions d'identifiants ou d'unités (ex. `WindowId(u32)`, `WorkspaceId(usize)`, `LogicalPoint`, `PhysicalRect`).
- Préfère les **machines à états typées** (enums ou Typestate pattern) plutôt que des combinaisons de booléens (`is_floating`, `is_fullscreen`, `is_minimized` -> `enum WindowMode`).
- Évite le clonage excessif (`.clone()`) pour contourner le borrow checker ; revois plutôt l'ownership ou utilise des indices/handles (ex. `slotmap` ou arènes).

---

## 4. Tests, Qualité et Workflow Copilot

### Exigences de Test
- Toute nouvelle logique dans le **Core** (algorithmes de tiling, gestion du focus, changement de workspace, géométrie) doit être accompagnée de tests unitaires couvrant les cas limites (0 fenêtre, 1 fenêtre, écrans multiples, fenêtres flottantes/plein écran).
- Utilise des mocks ou des traits pour tester les interactions sans dépendre d'un serveur d'affichage actif.

### Checklist avant chaque proposition de code
Avant de finaliser une réponse ou une modification de fichier, vérifie que :
1. `rust-router` (et les skills appropriés de `actionbook/rust-skills`) a bien été consulté.
2. Aucun `.unwrap()`, `.expect()` ou `panic!()` n'a été introduit hors des tests.
3. Le code passe `cargo clippy --all-targets` sans avertissement.
4. Le formatage respecte `cargo fmt`.
5. Les commentaires et la documentation (`///`) expliquent le **pourquoi** (contraintes système, invariants) plutôt que le **comment**.