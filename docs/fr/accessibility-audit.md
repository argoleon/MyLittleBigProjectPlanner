# Audit d’accessibilité (RGAA 4.1.2)

Avant la première mise en production, l’application interne et le portail de demandes ont été audités selon le RGAA 4.1.2, qui reprend le niveau AA des WCAG 2.1 (L17-US04, spécification §19). Cette page consigne l’échantillon, la méthode, le résultat de chaque critère et les corrections ; la [déclaration d’accessibilité](accessibility-statement.md) les résume pour les utilisateurs.

- **Date et version** : 21 décembre 2026, branche `feature/L17-US04-rgaa-accessibility` issue de `develop` (v0.16.0 et les stories L17 précédentes).
- **Méthode** : axe-core (règles WCAG 2.1 A et AA) sur chaque route de l’application et du portail, en modes clair et sombre, en français et en anglais, sur la stack de production avec des données réelles ; les pages lues dans une seule dimension à 320 px de large et avec l’espacement de texte du critère 10.12 ; les sept parcours clés au clavier seul, avec un focus visible à chaque étape ; une revue du code critère par critère ; les règles d’axe-core sur les repères, une fois sur chaque route. Un passage au lecteur d’écran Orca suit (voir plus bas).
- **Résultat** : 74 critères conformes, 1 non conforme, 31 non applicables : **98,7 %** des critères applicables sont respectés. L’application est **partiellement conforme**. Chaque correction s’accompagne d’un test qui échouait avant elle.

## Échantillon

| | Écran | Adresse |
| --- | --- | --- |
| E01 | Connexion | `/sign-in` |
| E02 | Accueil | `/` |
| E03 | Ticket | `/issues/:key` |
| E04 | Board Kanban | `/boards/:id` |
| E05 | Gantt | `/gantt` |
| E06 | Heatmap de charge | `/workload/heatmap` |
| E07 | Recherche | `/search` |
| E08 | Tableau de bord | `/dashboards/:id` |
| E09 | Mon compte | `/account` |
| E10 | Réglages d’un portail | `/portals/:id/general` |
| E11 | Déclaration d’accessibilité | `/accessibility` |
| E12 | Accueil du portail | `/portal/:slug` |
| E13 | Formulaire de demande | `/portal/:slug/new/:requestTypeId` |
| E14 | Demande du portail | `/portal/:slug/requests/:key` |
| E15 | Connexion au portail | `/portal/:slug/sign-in` |

Les contrôles automatiques couvrent chaque route, pas seulement l’échantillon (`web/e2e/a11y-routes.json`).

## Contrôles automatiques

| | |
| --- | --- |
| `web/e2e/a11y-routes-stack.spec.ts` | Chaque route × clair et sombre × français et anglais : aucune violation axe-core. Les pages marquées `reflow` : ni défilement horizontal ni texte coupé à 320 px (10.11), et avec l’espacement de texte du 10.12. |
| `web/e2e/keyboard-stack.spec.ts` | Se connecter, créer un ticket, déplacer une carte Kanban, affecter une ressource, lire la heatmap et son tableau, replanifier dans le Gantt, envoyer une demande au portail : au clavier seul, avec un focus visible à chaque étape. |
| `app.routes.spec.ts` (application et portail) | Échoue quand une route manque au balayage, ou y figure sans exister. |
| Tests unitaires | `axeViolations` et `landmarkViolations` (`ui/testing`) dans les specs des composants. |

Pour les lancer sur la stack de production locale : `just compose-up`, puis `just compose-e2e a11y-routes-stack keyboard-stack`. La CI les lance dans le job `deploy`.

## Résultats par thématique

| Thématique | Conformes | Non conformes | Non applicables |
| --- | --- | --- | --- |
| 1. Images | 6 | 0 | 3 |
| 2. Cadres | 0 | 0 | 2 |
| 3. Couleurs | 3 | 0 | 0 |
| 4. Multimédia | 0 | 0 | 13 |
| 5. Tableaux | 4 | 0 | 4 |
| 6. Liens | 2 | 0 | 0 |
| 7. Scripts | 5 | 0 | 0 |
| 8. Éléments obligatoires | 9 | 0 | 1 |
| 9. Structuration de l’information | 3 | 0 | 1 |
| 10. Présentation de l’information | 13 | 0 | 1 |
| 11. Formulaires | 13 | 0 | 0 |
| 12. Navigation | 9 | 0 | 2 |
| 13. Consultation | 7 | 1 | 4 |
| **Total** | **74** | **1** | **31** |

## Grille

Les intitulés sont des résumés ; voir le [RGAA 4.1.2](https://accessibilite.numerique.gouv.fr/methode/criteres-et-tests/) pour leur texte complet et leurs tests. C : conforme, NC : non conforme, NA : non applicable.

### 1. Images

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 1.1 | Chaque image porteuse d’information a une alternative textuelle | C | Les icônes Material Symbols sont `aria-hidden` à côté d’un texte visible ou d’un `aria-label` ; le logo du portail, le QR code de la double authentification et les graphiques (`role="img"` avec un résumé) ont une alternative ; règles axe-core `image-alt`, `svg-img-alt`, `role-img-alt` sur chaque route. |
| 1.2 | Chaque image de décoration est ignorée par les technologies d’assistance | C | Icônes `aria-hidden="true"` ; vignettes des pièces jointes et aperçu du logo en `alt=""`, leur nom étant écrit à côté. |
| 1.3 | Chaque alternative textuelle est pertinente | C | « Logo de {portail} », « QR code à scanner avec votre application d’authentification », résumés des graphiques donnant les chiffres. |
| 1.4 | L’alternative d’une image CAPTCHA ou de test en identifie la nature | NA | Le contrôle anti-robot du portail est une preuve de travail invisible : aucune image. |
| 1.5 | Un CAPTCHA a une solution d’accès alternative | NA | Aucun CAPTCHA à résoudre (voir 1.4). |
| 1.6 | Une image porteuse d’information a si nécessaire une description détaillée | C | Les graphiques d’avancement, de vélocité et de décompte sont suivis de leur tableau de données ; le Gantt et la heatmap ont une vue tableau équivalente. |
| 1.7 | Chaque description détaillée est pertinente | C | Les tableaux donnent toutes les valeurs que montre le dessin. |
| 1.8 | Les images texte sont remplacées par du texte stylé | C | Aucune image texte ; les logos de portail sont des logotypes, hors critère. |
| 1.9 | Les légendes d’images sont reliées à leur image | NA | Aucune image légendée. |

### 2. Cadres

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 2.1 | Chaque cadre a un titre | NA | Aucun cadre (`iframe`). |
| 2.2 | Chaque titre de cadre est pertinent | NA | Aucun cadre. |

### 3. Couleurs

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 3.1 | L’information n’est pas donnée par la couleur seule | C | Statuts, types et priorités sont écrits ; la heatmap affiche chaque charge et souligne une surcharge d’un contour ; les champs obligatoires portent un astérisque et `aria-required` ; les erreurs sont écrites. |
| 3.2 | Le contraste du texte est suffisant | C | Règle axe-core `color-contrast` sur chaque route, en clair et en sombre ; le texte dessiné dans les canvas du Gantt et de la heatmap utilise des paires de tons M3 distantes d’au moins 50, ce qui assure 4,5:1. |
| 3.3 | Les composants d’interface et éléments graphiques porteurs d’information sont contrastés | C | Les contours des champs utilisent `outline` M3 (au moins 3:1) ; l’indicateur de focus fait 3 px de `primary` ; l’information des graphiques et de la heatmap est aussi donnée en texte. |

### 4. Multimédia

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 4.1 | Les médias temporels préenregistrés ont une transcription ou une audiodescription | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.2 | Leur transcription ou audiodescription est pertinente | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.3 | Les médias synchronisés ont des sous-titres | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.4 | Leurs sous-titres sont pertinents | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.5 | Les médias préenregistrés ont une audiodescription synchronisée | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.6 | Leur audiodescription est pertinente | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.7 | Chaque média temporel est identifié | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.8 | Les médias non temporels ont une alternative | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.9 | Leur alternative est pertinente | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.10 | Le son déclenché automatiquement est contrôlable | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.11 | Les médias sont contrôlables au clavier et au pointeur | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.12 | Les médias non temporels sont compatibles avec les technologies d’assistance | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |
| 4.13 | Les médias sont compatibles avec les technologies d’assistance | NA | Aucun son ni vidéo dans l’interface ; les médias joints par les utilisateurs relèvent de leurs auteurs. |

### 5. Tableaux

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 5.1 | Un tableau de données complexe a un résumé | NA | Aucun tableau complexe : chaque tableau a une ligne d’en-têtes de colonnes. |
| 5.2 | Son résumé est pertinent | NA | Voir 5.1. |
| 5.3 | Un tableau de mise en forme reste compréhensible linéarisé | NA | Aucun tableau de mise en forme. |
| 5.4 | Le titre d’un tableau de données lui est associé | C | Un `caption`, un `aria-label` ou un `aria-labelledby` sur chaque tableau. Corrigé : le tableau du périmètre d’un sprint clos n’en avait pas. |
| 5.5 | Le titre d’un tableau de données est pertinent | C | Les titres nomment le contenu, comme le nom du sprint pour son périmètre. |
| 5.6 | Les en-têtes sont déclarés | C | Les en-têtes de `mat-table` sont des `th` ; le tableau de la heatmap déclare ses en-têtes de ligne (`scope="row"`) ; la grille du Gantt déclare ses en-têtes de colonne et nomme chaque ligne d’après son ticket. |
| 5.7 | Les cellules sont associées à leurs en-têtes | C | Tableaux simples : en-têtes par ligne et par colonne (règles axe-core `td-headers-attr`, `th-has-data-cells`). |
| 5.8 | Un tableau de mise en forme n’utilise pas d’élément de tableau de données | NA | Aucun tableau de mise en forme. |

### 6. Liens

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 6.1 | Chaque lien est explicite | C | Les intitulés nomment leur cible ; les liens icônes ont un `aria-label` qui la nomme. |
| 6.2 | Chaque lien a un intitulé | C | Règle axe-core `link-name` sur chaque route. |

### 7. Scripts

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 7.1 | Chaque script est compatible avec les technologies d’assistance | C | Composants Material et CDK avec leurs motifs ARIA ; la heatmap (`application` puis un tableau), le Gantt (`grid`) et le menu de déplacement du Kanban suivent les motifs ARIA. Corrigé : le focus se perdait après le déplacement d’une carte Kanban et à la fermeture du panneau de la heatmap. À confirmer avec Orca. |
| 7.2 | Chaque alternative à un script est pertinente | C | Les vues tableau du Gantt et de la heatmap donnent les mêmes informations et actions. |
| 7.3 | Chaque script est contrôlable au clavier et par tout dispositif de pointage | C | Les 7 parcours clés se font au clavier seul (`keyboard-stack.spec.ts`) ; chaque glisser-déposer a une alternative par menu ou bouton. |
| 7.4 | L’utilisateur contrôle les changements de contexte | C | Corrigé : une flèche sur une liste déroulante fermée changeait d’organisation ou de tableau de bord, ou enregistrait une préférence ; ces listes n’agissent plus que sur un choix dans leur liste ouverte. |
| 7.5 | Les messages de statut sont restitués par les technologies d’assistance | C | Zones `role="status"` et `role="alert"`, snack bars et `LiveAnnouncer`. Corrigé : déplacer une carte Kanban n’annonçait rien. À confirmer avec Orca. |

### 8. Éléments obligatoires

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 8.1 | Chaque page a un type de document | C | `<!doctype html>`. |
| 8.2 | Le code généré est valide | C | Gabarits Angular compilés en mode strict ; axe-core ne trouve ni identifiant dupliqué, ni imbrication erronée de listes ou de tableaux, ni ARIA invalide sur aucune route. |
| 8.3 | La langue par défaut est présente | C | `<html lang>` suit la langue de l’interface (vérifié par le balayage). |
| 8.4 | La langue par défaut est pertinente | C | `fr` ou `en`, selon le choix. |
| 8.5 | Chaque page a un titre | C | Chaque route déclare un titre traduit. |
| 8.6 | Chaque titre de page est pertinent | C | « Page · produit » ou « Page · portail ». |
| 8.7 | Chaque changement de langue est indiqué | C | Les noms de langue portent leur propre `lang`. |
| 8.8 | Le code de langue des changements est valide et pertinent | C | `fr`, `en`. |
| 8.9 | Les balises ne servent pas qu’à la présentation | C | Présentation en CSS uniquement. |
| 8.10 | Les changements de sens de lecture sont indiqués | NA | Langues de gauche à droite uniquement. |

### 9. Structuration de l’information

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 9.1 | L’information est structurée par des titres | C | Un `h1` par page (le balayage l’attend), sections en `h2` et `h3`. |
| 9.2 | La structure du document est cohérente | C | `header`, `nav`, `main`, `footer`. Corrigé : la cloche et le menu du compte étaient dans `main` ; le nom du produit et l’organisation du tiroir étaient hors de tout repère, sa liste une seconde navigation. |
| 9.3 | Chaque liste est correctement structurée | C | `ul`, `ol` ou `role="list"` ; règles axe-core `list`, `listitem`. |
| 9.4 | Chaque citation est indiquée | NA | Aucune citation hors texte riche des utilisateurs. |

### 10. Présentation de l’information

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 10.1 | Les feuilles de styles contrôlent la présentation | C | Aucun attribut de présentation. |
| 10.2 | Le contenu visible reste présent sans feuilles de styles | C | Contenu dans le balisage ; les icônes sont des ligatures de leur nom. |
| 10.3 | L’information reste compréhensible sans feuilles de styles | C | Ordre de lecture du balisage. |
| 10.4 | Le texte reste lisible à 200 % | C | Vérifié à 320 px de large, soit 400 % de 1280 px (voir 10.11). |
| 10.5 | Les couleurs de texte et de fond sont déclarées ensemble | C | Les jetons Material fixent les deux ; le mode clair ou sombre choisi s’applique désormais sur chaque page (il était ignoré hors de la mise en page principale). |
| 10.6 | Les liens dans le texte sont visibles autrement que par la couleur | C | Soulignés (style du navigateur conservé). |
| 10.7 | Le focus est visible | C | Corrigé : les indicateurs de focus forts de Material (3 px, `primary`) remplacent un voile peu visible ; la spec clavier vérifie un focus visible sur chaque élément atteint. |
| 10.8 | Les contenus cachés sont ignorés des technologies d’assistance | C | `aria-hidden` et `cdk-visually-hidden` employés à bon escient. |
| 10.9 | L’information n’est pas donnée par la forme, la taille ou la position seules | C | Positions et tailles (barres du Gantt, colonnes du Kanban) sont aussi écrites. |
| 10.10 | Idem, dans le code | C | Voir 10.9. |
| 10.11 | Le contenu s’affiche sans défilement horizontal à 320 px | C | Vérifié sur 27 pages lues dans une seule dimension (tableaux, boards, Gantt et heatmap sont bidimensionnels). Corrigé : détails d’une série, valeurs sélectionnées longues, un libellé français, le nom du portail, les marges des cartes d’authentification. |
| 10.12 | L’espacement du texte peut être augmenté sans perte | C | Vérifié sur les mêmes pages avec l’espacement du critère. Corrigé : les libellés de la navigation étaient coupés. |
| 10.13 | Les contenus apparaissant au survol ou au focus sont contrôlables | C | Infobulles Material : fermées par Échap, maintenues au survol. |
| 10.14 | Les contenus révélés en CSS au survol sont accessibles au clavier | NA | Aucun contenu révélé en CSS au survol. |

### 11. Formulaires

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 11.1 | Chaque champ a une étiquette | C | `mat-label`, ou `aria-label` pour les champs dans les tableaux ; règle axe-core `label`. |
| 11.2 | Chaque étiquette est pertinente | C | Les étiquettes nomment la valeur attendue. |
| 11.3 | Les étiquettes des champs de même fonction sont cohérentes | C | Clés de traduction partagées. |
| 11.4 | Chaque étiquette est accolée à son champ | C | Étiquettes flottantes dans le champ. |
| 11.5 | Les champs de même nature sont regroupés | C | `fieldset` (scopes des tokens), `role="radiogroup"`, `role="group"`. |
| 11.6 | Chaque regroupement a une légende | C | `legend` ou `aria-labelledby`. |
| 11.7 | Chaque légende est pertinente | C | Elles nomment le groupe, comme « Scopes » pour ceux d’un token. |
| 11.8 | Les options de même nature d’une liste sont regroupées | C | `mat-optgroup` avec un libellé (sélecteur de tableau de bord). |
| 11.9 | Chaque intitulé de bouton est pertinent | C | Les boutons icônes nomment leur objet (« Déplacer PLAT-12 ») ; règle axe-core `button-name`. |
| 11.10 | Le contrôle de saisie est utilisé de manière pertinente | C | Champs obligatoires signalés, erreurs en `mat-error` reliées par `aria-describedby`. Corrigé : une aide de la fenêtre des ressources était hors de son champ. |
| 11.11 | Le contrôle de saisie propose une correction | C | Les erreurs disent ce qui est attendu (« Au moins 12 caractères »). |
| 11.12 | Les données peuvent être modifiées, vérifiées ou confirmées avant envoi | C | Suppressions, révocations et effacement confirmés dans une fenêtre. |
| 11.13 | La finalité d’un champ de données personnelles peut être déduite | C | `autocomplete` sur les champs d’email, de nom, de mot de passe et de code à usage unique. |

### 12. Navigation

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 12.1 | Chaque ensemble de pages a au moins deux systèmes de navigation | C | Application : le menu et la recherche. Portail : un ensemble de pages très restreint, chaque page atteinte depuis son accueil (cas particulier du critère). |
| 12.2 | Les menus sont au même endroit sur chaque page | C | Une seule mise en page pour l’application, une pour le portail. |
| 12.3 | Le plan du site est pertinent | NA | Pas de plan du site. |
| 12.4 | Le plan du site est atteignable de manière identique | NA | Pas de plan du site. |
| 12.5 | Le moteur de recherche est atteignable de manière identique | C | « Recherche » dans le menu de chaque page. |
| 12.6 | Les zones de regroupement de contenus peuvent être atteintes ou évitées | C | Repères `banner`, `navigation`, `main`, `contentinfo`, nommés quand ils se répètent (règles axe-core des repères dans les tests unitaires) ; voir 9.2 pour les corrections. |
| 12.7 | Un lien d’évitement vers le contenu principal est présent | C | Corrigé : le portail n’en avait pas ; un composant partagé désormais. |
| 12.8 | L’ordre de tabulation est cohérent | C | Ordre du DOM ; focus restitué après une fenêtre, un déplacement de carte ou un panneau (corrections en 7.1). |
| 12.9 | La navigation ne contient pas de piège au clavier | C | Aucun dans les parcours clés ; les fenêtres gardent le focus jusqu’à leur fermeture, notamment par Échap. |
| 12.10 | Les raccourcis d’une seule touche sont contrôlables | C | Les touches n’agissent que dans le composant qui a le focus (Gantt, heatmap, calendrier). |
| 12.11 | Les contenus additionnels apparaissant au survol, au focus ou à l’activation sont atteignables au clavier | C | Menus, panneaux et fenêtres prennent le focus. |

### 13. Consultation

| Critère | Résumé | Résultat | Preuve |
| --- | --- | --- | --- |
| 13.1 | L’utilisateur contrôle chaque limite de temps | **NC** | Une session se termine après 8 heures sans activité (`SESSION_IDLE_MINUTES`), sans avertissement ni moyen de la prolonger. Les administrateurs peuvent la porter au-delà de 20 heures ; un avertissement est prévu. |
| 13.2 | Aucune nouvelle fenêtre ne s’ouvre sans action de l’utilisateur | C | Seul le lien vers un portail depuis ses réglages, au clic, qui annonce l’ouverture d’une nouvelle fenêtre. |
| 13.3 | Les documents bureautiques téléchargeables ont une version accessible | C | Les exports existent en XLSX et en CSV, du texte brut. |
| 13.4 | La version accessible offre la même information | C | Mêmes colonnes et lignes. |
| 13.5 | Les contenus cryptiques ont une alternative | NA | Aucun. |
| 13.6 | Cette alternative est pertinente | NA | Aucun. |
| 13.7 | Les changements brusques de luminosité sont correctement utilisés | NA | Aucun. |
| 13.8 | Les contenus en mouvement ou clignotants sont contrôlables | C | Seulement des indicateurs de progression pendant un chargement. |
| 13.9 | Le contenu est consultable quelle que soit l’orientation | C | Aucun verrouillage d’orientation. |
| 13.10 | Les gestes complexes ont une alternative simple | C | Le glisser-déposer (Kanban, backlog, tableaux de bord, listes de configuration, Gantt) a un menu, des boutons ou une fenêtre. |
| 13.11 | Les actions au pointeur peuvent être annulées | C | Actions au relâchement ; un glissement reposé à son point de départ ne change rien. |
| 13.12 | Les fonctionnalités déclenchées par le mouvement ont une alternative | NA | Aucune. |

## Corrections

| Critères | Défaut | Test de non-régression |
| --- | --- | --- |
| 10.5 | Le mode clair ou sombre choisi était ignoré sur les pages hors de la mise en page principale (connexion, mots de passe, consentement). | `provide-material.spec.ts` |
| 10.7 | Le focus était un voile peu visible : les indicateurs de focus forts de Material désormais. | `keyboard-stack.spec.ts` |
| 7.1, 7.5, 12.8 | Une carte Kanban déplacée depuis son menu n’annonçait rien et perdait le focus. | `board-page.spec.ts` |
| 9.2, 12.6 | La cloche des notifications et le menu du compte étaient dans le contenu principal, pas dans l’en-tête. | `app.spec.ts` (application) |
| 11.10 | Le bouton d’effacement et l’aide de la fenêtre des ressources étaient hors de leur champ. | `resources.spec.ts` |
| 7.1, 12.8 | Fermer le panneau de détail de la heatmap perdait le focus. | `heatmap-page.spec.ts` |
| 10.11 | À 320 px : les détails d’une série récurrente, les valeurs sélectionnées longues, un libellé français, le nom du portail et les marges des cartes d’authentification. | `a11y-routes-stack.spec.ts` |
| 12.7 | Le portail n’avait pas de lien d’évitement. | `app.spec.ts` (portail) |
| 5.4 | Le tableau du périmètre d’un sprint clos n’avait pas de titre. | `backlog-view.spec.ts` |
| 10.12 | Avec un espacement de texte augmenté, les libellés de la navigation étaient coupés. | `shell.spec.ts`, `a11y-routes-stack.spec.ts` |
| 9.2, 12.6 | Le nom du produit et l’organisation du tiroir étaient hors de tout repère, sa liste une seconde navigation ; de même pour le nom du produit des pages de connexion. | `shell.spec.ts`, `auth-layout.spec.ts` |
| 7.4 | Une flèche sur une liste déroulante fermée changeait d’organisation ou de tableau de bord, ou enregistrait une préférence ou le rôle d’un partage. | `menus.spec.ts`, `dashboards-page.spec.ts`, `account-page.spec.ts`, `share-dashboard-dialog.spec.ts` |
| — | Pas de déclaration d’accessibilité : une page dans l’application et dans le portail, liée depuis chaque page. | `accessibility-statement.spec.ts`, `accessibility-page.spec.ts` |

## Ce qui reste

- **13.1, non conforme** : une session se termine après 8 heures sans activité, sans avertissement (`SESSION_IDLE_MINUTES`, voir `deploy/README.md`). Un avertissement avec un moyen de prolonger la session demande que l’API donne le temps restant ; il est prévu. D’ici là, les administrateurs peuvent porter la limite au-delà de 20 heures.
- **Passage au lecteur d’écran** : 7.1 et 7.5 sont à confirmer avec Orca, selon la liste ci-dessous. Le champ de requête de la recherche et du Gantt est un `textarea` multiligne dont l’autocomplétion de Material fait une `combobox`, rôle qu’ARIA n’autorise pas sur un `textarea` (une bonne pratique d’axe-core, pas une règle WCAG) : à écouter avec Orca aussi.

## Liste de contrôle au lecteur d’écran (Orca)

Orca sous Linux, avec Firefox puis Chromium ; l’application et un portail de la stack locale (`just compose-up`). À chaque étape, noter ce qui a été entendu quand cela diffère de l’attendu.

| | Étape | Attendu |
| --- | --- | --- |
| Lien d’évitement | Premier Tab sur une page, puis Entrée. | « Aller au contenu, lien » ; la lecture reprend au titre de la page. |
| Repères et titres | Listes des repères et des titres d’Orca (touches H et M en mode navigation). | En-tête, navigation principale, contenu principal, pied de page ; un titre de niveau 1 par page. |
| Connexion | Les champs, puis un mauvais mot de passe. | Chaque champ lu avec son étiquette ; l’erreur lue sans déplacement. |
| Créer un ticket | Page du projet, « Nouveau ticket », résumé, Créer. | La fenêtre lue avec son titre ; le nouveau ticket affiché. |
| Kanban | « Déplacer {clé} », puis une colonne dans son menu. | « {clé} déplacé dans {colonne}. » ; le focus revenu sur le bouton « Déplacer » de la carte. |
| Affectation | Page du ticket, « Ajouter une ressource », le champ Ressource. | Suggestions lues comme des options ; l’affectation listée une fois enregistrée. |
| Heatmap | Flèches dans la grille, Entrée sur une cellule, puis « Fermer le détail » ; puis la vue Tableau. | Chaque cellule lue avec ressource, jour et charge ; le panneau lu ; le focus revenu sur la cellule ; le tableau lu avec ses en-têtes. |
| Gantt | Flèches dans la grille, flèche droite sur un ticket, puis Entrée. | Chaque ligne lue avec son ticket ; « Entrée pour enregistrer, Échap pour annuler. » ; « {clé} replanifié. » |
| Champ de requête | Page Recherche : taper `status = `. | Le champ lu comme modifiable ; les suggestions lues ; une choisie par Entrée. |
| Listes déroulantes | Flèche sur le sélecteur Organisation fermé. | La liste s’ouvre ; l’organisation ne change pas. |
| Messages de statut | Mon compte : changer le fuseau horaire dans sa liste ouverte. | « Préférences enregistrées. » lu. |
| Demande au portail | Accueil du portail, un type de demande, le formulaire, « Envoyer la demande ». | Champs et erreurs lus ; la page de la demande lue depuis son titre. |

Résultats : à compléter après le passage ; la déclaration cite alors Orca parmi ses outils.
