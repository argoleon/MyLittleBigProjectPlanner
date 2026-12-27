# Déclaration d’accessibilité

My Little Big Project Planner s’engage à rendre son application et ses portails de demandes accessibles, conformément au référentiel général d’amélioration de l’accessibilité RGAA 4.1.2, qui reprend le niveau AA des WCAG 2.1.

Cette déclaration s’applique à l’application et aux portails de demandes de cette version du logiciel. Elle figure aussi dans le logiciel, sur la page « Accessibilité » liée depuis chaque page (`/accessibility` dans l’application, `/portal/<portail>/accessibility` dans un portail). Une organisation qui déploie le logiciel peut l’adapter, en particulier son contact.

## État de conformité

Cette version est **partiellement conforme** au RGAA 4.1.2, en raison de la non-conformité énumérée ci-dessous.

## Résultats des tests

L’audit établit que **98,7 %** des critères applicables du RGAA sont respectés : 74 critères conformes, 1 non conforme, 31 non applicables. La grille, critère par critère, figure dans l’[audit d’accessibilité](accessibility-audit.md).

## Contenus non accessibles

### Non-conformité

- Une session se termine après 8 heures sans activité, sans avertissement ni moyen de la prolonger (critère 13.1). L’administrateur du déploiement peut porter cette limite au-delà de 20 heures (`SESSION_IDLE_MINUTES`, voir la [référence de configuration](operations/configuration.md)).

### Contenus non soumis à l’obligation d’accessibilité

- Les contenus rédigés ou joints par les utilisateurs (descriptions de tickets, commentaires, pièces jointes) relèvent de leurs auteurs.

## Établissement de cette déclaration

Cette déclaration a été établie le 21 décembre 2026.

### Technologies utilisées

HTML, CSS, JavaScript, WAI-ARIA, SVG.

### Environnement de test

- Chromium (Playwright) sous Linux, à 1280 et 320 pixels de large, en modes clair et sombre, en français et en anglais.
- Clavier seul pour les parcours clés.
- Le lecteur d’écran Orca sous Linux pour les parcours clés.

### Outils

- axe-core, avec Playwright, sur chaque écran de l’application et du portail.
- Les contrôles automatiques de la redistribution (320 px) et de l’espacement du texte décrits dans l’[audit](accessibility-audit.md).

### Pages vérifiées

Connexion, accueil, un ticket, un board Kanban, le Gantt, la heatmap de charge, la recherche, un tableau de bord, Mon compte, les réglages d’un portail, la déclaration d’accessibilité ; dans un portail : son accueil, un formulaire de demande, une demande et la page de connexion. Les contrôles automatiques couvrent chaque écran.

## Retour d’information et contact

Si vous ne pouvez pas utiliser un contenu ou un service, signalez-le à l’administrateur de votre organisation, qui pourra vous proposer une alternative accessible. Signalez un défaut du logiciel lui-même sur le [suivi des tickets du projet](https://github.com/argoleon/MyLittleBigProjectPlanner/issues).

## Voies de recours

En France, si vous avez signalé un défaut sans obtenir de réponse satisfaisante, vous pouvez saisir le Défenseur des droits :

- par le [formulaire en ligne](https://formulaire.defenseurdesdroits.fr/) ;
- par courrier : Défenseur des droits, Libre réponse 71120, 75342 Paris CEDEX 07.
