# My Little Big Project Planner

[English](README.md) · **Français**

Un outil open source de gestion de projets et de tickets, sous licence AGPL-3.0.

- **Paramétrage personalisable** : types de tickets, champs personnalisés, workflows et écrans, partagés entre projets.
- **Portails de demande** pour les utilisateurs internes, les clients et les fournisseurs, avec dépôt anonyme possible.
- **Portefeuilles, programmes et projets** dans une hiérarchie multi-parent, avec des agrégats qui ne comptent jamais deux fois le même projet.
- **Planification** : Gantt multi-projets, boards Kanban et Scrum, sprints, versions.
- **Gestion fine de la charge** : affectation en pourcentage, en heures par jour ou en effort total, sur plusieurs périodes ; contrôle de la capacité journalière ; tâches récurrentes.
- **API REST et serveur MCP** pour que les assistants IA travaillent sur vos projets, toujours avec les droits de l’utilisateur.

> **État** : les fonctionnalités de la première version (MVP) sont développées ; il reste la recette finale sur des serveurs proches de la production. Jusqu’à la version 1.0, une version peut apporter des changements incompatibles : lisez les [notes de version](https://github.com/argoleon/MyLittleBigProjectPlanner/releases) avant de mettre à jour.

![Heatmap de charge : charge journalière par personne sur huit semaines](docs/mockups/previews/01-workload-heatmap.png)

## Stack

Angular en Material Design 3 · Rust (Axum, SQLx, Tokio) · PostgreSQL · Docker Compose, prêt pour la scalabilité horizontale.

## Documentation

| Document | Contenu |
| --- | --- |
| [Spécification technico-fonctionnelle](docs/fr/specification.md) | Décisions, modèle de données, architecture, API, MCP, exigences non fonctionnelles, découpage en lots et planning du MVP |
| [Spécification, PDF](docs/fr/specification.pdf) | Le même document, avec les schémas d’architecture et de planning d’origine |
| [Maquettes](docs/mockups/README.fr.md) | 25 écrans couvrant le périmètre du MVP |
| [CLAUDE.md](CLAUDE.md) (anglais) | Règles de développement pour Claude Code et les contributeurs |
| [Contribuer](CONTRIBUTING.md) (anglais) | Signaler un problème, installer l’environnement, ce qu’un changement demande ; l’[accord de licence de contribution](CLA.fr.md) (projet) |

Toute la documentation existe aussi en anglais : [spécification](docs/en/specification.md) et [maquettes](docs/mockups/README.md). La spécification française est l’originale ; l’anglaise en est la traduction.

## Licence

[GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`).

Copyright (C) 2026 Jérémy Achard

Vous pouvez l’utiliser, le modifier et le redistribuer, y compris en entreprise. Si vous distribuez une version modifiée, ou si des utilisateurs y accèdent par le réseau, vous devez leur proposer son code source sous la même licence. Le lien **Code source** au pied de chaque page sert à cela : faites-le pointer vers votre code (`PROJECT_SOURCE_URL` dans `web/projects/ui/src/lib/components/source-link.ts`).

Les versions jusqu’à la v0.17.1 ont été publiées sous licence MIT et restent disponibles sous cette licence.
