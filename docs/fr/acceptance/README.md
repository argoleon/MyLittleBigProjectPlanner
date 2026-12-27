# Scénarios de recette

Les scénarios que les utilisateurs clés déroulent sur l’environnement de recette avant qu’une version parte en production : un par récit utilisateur du MVP, regroupés par lot (spécification §20). In English: [Acceptance scenarios](../../en/acceptance/README.md).

Comment une version passe de sa branche de version à la production, et la liste de contrôle du go/no-go qui lit les résultats : [Mise en production](../operations/go-live.md).

## Lots

| Lot | Niveau | Scénarios | Manuels | Automatisés | Preuves |
| --- | --- | --- | --- | --- | --- |
| [L01 Socle technique](l01.md) | essentiel | 8 | 0 | 2 | 6 |
| [L02 Identités, rôles, droits](l02.md) | essentiel | 9 | 1 | 7 | 1 |
| [L03 Hiérarchie](l03.md) | essentiel | 6 | 1 | 5 | 0 |
| [L04 Configuration de projet](l04.md) | essentiel | 8 | 0 | 8 | 0 |
| [L05 Tickets et collaboration](l05.md) | essentiel | 9 | 1 | 8 | 0 |
| [L06 Recherche et Kanban](l06.md) | essentiel, important | 8 | 0 | 8 | 0 |
| [L07 Ressources et capacité](l07.md) | essentiel | 6 | 0 | 6 | 0 |
| [L08 Affectations, workload](l08.md) | essentiel, important | 10 | 2 | 8 | 0 |
| [L09 Scrum et versions](l09.md) | important | 7 | 3 | 4 | 0 |
| [L10 Temps passés](l10.md) | important | 3 | 0 | 3 | 0 |
| [L11 Récurrences, créneaux](l11.md) | essentiel | 6 | 2 | 4 | 0 |
| [L12 Gantt](l12.md) | essentiel | 6 | 0 | 5 | 1 |
| [L13 Portail](l13.md) | essentiel | 7 | 2 | 5 | 0 |
| [L14 Tableaux de bord](l14.md) | important | 4 | 0 | 4 | 0 |
| [L15 API publique et OAuth](l15.md) | essentiel | 7 | 2 | 5 | 0 |
| [L16 MCP](l16.md) | important | 5 | 3 | 2 | 0 |
| [L17 Industrialisation, recette](l17.md) | essentiel | 7 | 0 | 0 | 7 |

Chaque lot essentiel doit être recetté pour le go : chacun de ses scénarios réussi, ou en échec avec un contournement accepté par le product owner. Les lots importants (L09, L10, L14, L16, et certains récits de L06 et L08) ne bloquent pas le go à eux seuls : leurs échecs sont listés à la réunion de go/no-go, chacun avec sa décision.

## Natures de scénario

- **Manuel** : un utilisateur clé déroule les étapes sur l’environnement de recette et vérifie les résultats attendus.
- **Automatisé** : un test Playwright de la CI déroule le parcours principal sur la stack de production (`Automatisé par` le nomme). Le responsable de la mise en production le coche une fois la CI de la branche de version au vert sur la candidate. Un utilisateur clé peut aussi rejouer ses étapes.
- **Preuve** : un récit technique que personne ne peut recetter depuis les écrans. Le responsable de la mise en production vérifie la preuve nommée (un job de CI, un rapport, un document) au regard des résultats attendus.

*Qui* donne le rôle de l’utilisateur clé du scénario : membre, chef de projet, gestionnaire de ressources, administrateur de l’organisation, demandeur, agent du portail, exploitant ou responsable de la mise en production.

## Dérouler un tour

Un tour, c’est une version candidate sur l’environnement de recette, suivie dans un ticket GitHub.

1. Le responsable de la mise en production déploie la candidate et vérifie l’environnement : `just deploy acceptance v0.17.0-rc.1` (voir [Environnements](../operations/environments.md)).
2. Il ouvre le ticket du tour : `just acceptance-round v0.17.0-rc.1`. Il liste chaque scénario du catalogue à cette version, non coché, avec sa nature et son *Qui*.
3. Les utilisateurs clés déroulent leurs scénarios manuels, dans l’ordre qu’ils veulent, sur leurs propres données : ils créent les projets, membres et tickets que demandent les prérequis. Quand un scénario réussit, ils le cochent.
4. Quand il échoue, ils le laissent non coché et ouvrent une **anomalie** : un ticket GitHub étiqueté `acceptance`, dont le titre commence par l’identifiant du scénario (`L05-US03 : le commentaire n’est pas enregistré`), avec les étapes, ce qu’ils ont vu, ce qu’ils attendaient, et des captures. Ils la citent dans un commentaire du ticket du tour. Si un contournement existe et que le product owner l’accepte, le scénario est coché avec un commentaire qui nomme le contournement.
5. Le responsable de la mise en production coche les scénarios automatisés d’après la CI de la candidate, et les scénarios de preuve d’après leurs preuves.
6. Les anomalies bloquantes sont corrigées sur la branche de version, et une nouvelle candidate ouvre un nouveau tour. `just acceptance-round v0.17.0-rc.2 <ticket précédent> L05 L08-US03` garde les scénarios cochés au tour précédent, sauf ceux des lots et scénarios nommés, que les corrections ont touchés : ils sont déroulés à nouveau.

Le ticket du tour est la trace de la campagne : la réunion de go/no-go lit le dernier.

## Écrire des scénarios

`just docs-check` vérifie le catalogue : chaque page dans les deux langues avec les mêmes scénarios, natures et tests ; chaque scénario complet ; chaque test nommé présent dans `web/e2e/`. Un nouveau récit reçoit son scénario sur la page de son lot, au même format que les autres. La page anglaise utilise `Story`, `Kind` (`manual`, `automated`, `evidence`), `Automated by`, `Evidence`, `Who`, `Prerequisites` et `Expected` ; la page française `Récit`, `Nature` (`manuel`, `automatisé`, `preuve`), `Automatisé par`, `Preuve`, `Qui`, `Prérequis` et `Attendu`. Un scénario de preuve a des lignes `- Preuve : …` à la place des étapes.
