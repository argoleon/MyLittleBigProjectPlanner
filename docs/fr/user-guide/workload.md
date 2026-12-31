# Ressources et charge

Comment planifier le travail des personnes : ressources et équipes, capacité et calendriers, absences, affectations des ressources aux tickets, heatmap de charge, recherche de disponibilité et surcharges. Tout se trouve sous **Charge** dans la navigation, sauf les affectations, qui se font sur la page d’un ticket.

In English: [Resources and workload](../../en/user-guide/workload.md)

## Qui peut faire quoi

| Action | Qui |
| --- | --- |
| Consulter les ressources, équipes, calendriers, absences, la heatmap et les disponibilités | Tous les membres internes |
| Créer et modifier les ressources, équipes, périodes de capacité et calendriers | Admins de l’organisation et gestionnaires de ressources |
| Déclarer une absence | La personne liée à la ressource, les admins de l’organisation et les gestionnaires de ressources |
| Affecter des ressources à un ticket | Les rôles qui ont la permission **Affecter des ressources** sur le projet du ticket |
| Forcer une surcharge | Les rôles qui ont la permission **Forcer la surcharge** sur le projet du ticket |
| Modifier la capacité par défaut, la tolérance et le mode de surcharge | Admins de l’organisation (**Administration** › **Charge**) |

**Gestionnaire de ressources** est un rôle d’organisation, attribué à un membre dans l’[administration](administration.md). Parmi les rôles de nœud par défaut, **Chef de projet** et **Administrateur de nœud** ont les deux permissions d’affectation ; la page [Portefeuilles, programmes et projets](projects.md) explique comment attribuer un rôle sur un nœud.

## Ressources

Une ressource est ce sur quoi le travail est planifié. Elle est distincte du compte utilisateur :

- une **Personne**, liée au compte d’un membre (la ressource affiche alors le nom du membre), ou sans compte, pour un sous-traitant qui ne se connecte jamais ;
- une **Ressource générique**, un rôle non nominatif comme « Développeur Rust », remplacé plus tard par une personne.

Un membre est lié à une ressource au plus. Quand un membre quitte l’organisation, sa ressource reste, déliée et inactive, sous le nom qu’elle affichait. Une ressource n’est jamais supprimée : inactive, elle n’est plus proposée pour de nouvelles affectations.

### Créer une ressource

1. Ouvrez **Charge** › **Ressources** et choisissez **Nouvelle ressource**.
2. Choisissez le **Type** : **Personne** ou **Ressource générique**.
3. Pour une personne, cherchez le **Compte lié** par nom ou e-mail ; pour une personne sans compte, laissez-le vide et saisissez le **Nom**. Pour une ressource générique, saisissez le **Rôle**.
4. Renseignez au besoin la **Fonction** et le **Site** : le site détermine les jours fériés et fermetures qui s’appliquent (voir [Calendriers](#calendriers)).
5. Choisissez **Créer**.

La liste se filtre par type (**Personnes**, **Génériques**) et par statut (**Actives**, **Inactives**), et se recherche par nom ou fonction.

### La page d’une ressource

![La page d’Inès Moreau, designer : informations, absences, capacité des quatre prochaines semaines et capacité hebdomadaire](images/resource.png)

La page d’une ressource présente ses informations et trois onglets :

- **Capacité et calendrier** : ses **Absences**, la **Capacité des 4 prochaines semaines** (heures disponibles après jours fériés, fermetures et absences), ses périodes de **Capacité hebdomadaire** et un calendrier mensuel des jours travaillés, fermés et fériés.
- **Affectations** : les tickets sur lesquels elle travaille, regroupés par projet, avec leurs périodes et leur charge. **Afficher les affectations passées** ajoute celles qui sont terminées. Le temps passé sur des tickets que vous n’avez pas le droit de voir est regroupé sous **Occupé**, avec seulement ses périodes et ses heures.
- **Tâches récurrentes** : les séries auxquelles elle participe (voir [Tâches récurrentes](recurring-tasks.md)).

Chaque membre retrouve sa propre ressource depuis la page de son compte, avec **Mes absences**.

### Remplacer une ressource générique par une personne

Sur la page d’une ressource générique, **Remplacer par une personne** transfère ses affectations à une personne à partir d’aujourd’hui ; les jours passés restent sur la ressource générique. La fenêtre liste ce qui est transféré et vérifie d’abord la capacité de la personne. Cochez **Désactiver … ensuite** pour retirer la ressource générique dans la foulée, puis choisissez **Remplacer**.

## Équipes

Les équipes regroupent des ressources pour filtrer la heatmap, la recherche de disponibilité et les gadgets des tableaux de bord. Une ressource peut appartenir à plusieurs équipes. On n’affecte jamais une équipe : une affectation vise toujours une ressource.

Sous **Charge** › **Équipes**, **Nouvelle équipe** demande un nom (dans chaque langue) et une description. Sur la page d’une équipe, **Ajouter une ressource** y ajoute des membres, et la carte **Charge et capacité** compare la charge planifiée à la capacité de ses membres actifs, par semaine ou par mois. Supprimer une équipe conserve ses ressources et leurs affectations.

## Capacité

La capacité d’une ressource, ce sont les heures qu’elle peut travailler chaque jour. C’est aussi la charge maximale de ce jour.

- La **Capacité hebdomadaire** donne les heures par jour de la semaine, ce qui couvre le temps partiel : par exemple 7 h du lundi au jeudi et 3,5 h le vendredi. Un jour à 0 h n’est pas travaillé.
- La capacité est historisée : **Nouvelle période** ajoute une période qui s’applique **À partir du** jour choisi jusqu’à la période suivante, avec un **Libellé** facultatif comme « Temps partiel 80 % ». Une période qui commence après aujourd’hui est signalée comme planifiée.
- Sans aucune période, c’est le **Défaut de l’organisation** qui s’applique. Les admins de l’organisation le fixent.

La capacité d’un jour, ce sont les heures de la semaine type, moins les jours fériés et fermetures, moins les absences.

## Calendriers

Les calendriers portent les jours fériés et les exceptions datées. Sous **Charge** › **Calendriers** :

- le **Calendrier de l’organisation** s’applique à toute ressource sans site ;
- chaque **Site** (créé avec **Nouveau site**) s’applique aux ressources qui y sont rattachées.

Chaque calendrier a un jeu de **Jours fériés** : **France**, **France, Alsace-Moselle** (avec le Vendredi saint et la Saint-Étienne), **Aucun jour férié**, ou pour un site **Ceux de l’organisation**. Les jours fériés sont calculés pour toutes les années. Sur la page d’un calendrier, **Ajouter une exception** enregistre un **Férié ajouté**, un jour **Fermé** (fermeture, pont) ou un jour **Travaillé** qui annule un jour férié.

Une ressource peut aussi avoir ses propres exceptions, saisies par un gestionnaire sur son calendrier mensuel. Le niveau le plus proche l’emporte : les exceptions de la ressource, puis celles de son site, puis celles de l’organisation. L’effet des calendriers sur les dates des tickets est décrit dans [Planification et Gantt](gantt.md).

## Absences

**Déclarer une absence**, sur la page d’une ressource, demande :

- un **Type** : **Congé**, **Formation** ou **Autre absence** ;
- un **Premier jour** et un **Dernier jour**, inclus ; **Commence à midi (le matin est travaillé)** et **Finit à midi (l’après-midi est travaillé)** donnent des demi-journées, qui retirent chacune la moitié de la capacité du jour ;
- un **Commentaire** facultatif, que seuls la personne et les gestionnaires lisent.

Les absences d’une ressource ne se chevauchent jamais. Tous les membres internes en voient les dates et le type.

L’effet d’une absence sur les affectations dépend de leur mode. Une affectation en pourcentage tombe à 0 ce jour-là. En heures par jour ou en effort total, les heures restent où elles sont et deviennent un conflit : le ticket affiche « 7 h à replanifier : la ressource est absente » avec les jours, et l’absence indique les heures en conflit. Rien n’est déplacé automatiquement ; le conflit disparaît dès que le segment ou l’absence change. Le projet est prévenu par l’événement de notification **Conflit d’absence** de ses règles de notification (voir [Administration](administration.md)).

## Affectations

Une affectation relie une ressource à un ticket. Elle se fait sur la page du ticket, dans la carte **Affectations**, qui affiche le total planifié et chaque ressource affectée.

### Affecter une ressource à un ticket

1. Sur le ticket, choisissez **Ajouter une ressource**.
2. Choisissez la **Ressource**, par nom ou fonction.
3. Décrivez le travail en un ou plusieurs **Segments**. Chacun a une période et un mode :

   | Mode | Exemple | Charge d’un jour |
   | --- | --- | --- |
   | **Pourcentage** | 50 % du 3 au 14 mars | Cette part de la capacité du jour : 50 % d’un vendredi à 3,5 h font 1,75 h, un jour férié 0 |
   | **Heures par jour** | 2 h par jour du 3 au 14 mars | Ces heures, chaque jour ouvré |
   | **Effort total** | 40 h du 3 au 28 mars | Les heures réparties uniformément sur les jours ouvrés |

   **Ajouter un segment** enchaîne une autre période, par exemple 4 h par jour la première semaine puis 2 h par jour la deuxième.
4. Cochez **Affectation provisoire** pour une réservation à confirmer.
5. Vérifiez l’aperçu de la charge, puis choisissez **Enregistrer**.

L’aperçu de la charge montre, pour chaque jour, la **Capacité**, la **Charge existante**, **Cette affectation** et le **Total**, les jours en surcharge mis en évidence.

À savoir :

- Les segments ne se chevauchent jamais et restent entre les dates de début et d’échéance du ticket, quand il en a. Si ces dates changent ensuite, le ticket signale que certains segments en sortent ; rien n’est bloqué.
- Une ressource a une seule affectation par ticket : une nouvelle période en est un nouveau segment.
- Plusieurs ressources peuvent travailler sur le même ticket, chacune avec son affectation. La charge du ticket est leur somme.
- Pour réserver quelqu’un sur un projet sans tâche précise, créez un ticket pour cette activité et affectez-y la ressource.
- Déplacer un ticket dans le Gantt propose de décaler ses affectations (voir [Planification et Gantt](gantt.md)).

### Affectations provisoires

Une affectation provisoire est hachurée dans la heatmap. Le fait qu’elle compte ou non dans le contrôle de surcharge est un réglage de l’organisation (elle compte par défaut). **Confirmer** la rend ferme ; si la confirmation surcharge la ressource, les mêmes règles de surcharge s’appliquent.

## La heatmap de charge

![La heatmap de charge de l’équipe site par semaine : la charge de chacun en pourcentage de sa capacité, et une semaine d’absence](images/heatmap.png)

**Charge** › **Heatmap** présente les ressources actives par période, colorées selon leur taux d’occupation : **Moins de 40 %**, **40 à 70 %**, **70 à 95 %**, **95 à 100 %**, et **Surcharge** au-delà de la capacité plus la tolérance. La charge provisoire est hachurée, les absences sont signalées, et le temps passé sur des tickets que vous ne voyez pas compte comme confidentiel.

- **Échelle** : **Jour** (quatre semaines), **Semaine** (huit semaines) ou **Mois** (six mois). Les flèches reculent ou avancent d’un écran entier ; **Aujourd’hui** y revient.
- **Équipe** ne garde que les membres d’une équipe.
- **Portefeuille, programme ou projet** garde les ressources qui ont de la charge sur ce nœud dans la période. Toute leur charge reste affichée, et le détail marque les tickets du filtre d’un **Du filtre**.
- **Inclure les provisoires** (activé par défaut) compte les affectations provisoires.

La ligne au-dessus de la grille résume le nombre de ressources, la période et le nombre de surcharges.

Sélectionnez une case pour voir ce qui compose la charge : les totaux **Capacité**, **Planifié** et **Écart**, puis chaque ticket avec ses segments, les occurrences à venir des [tâches récurrentes](recurring-tasks.md), et les surcharges forcées sur la période.

Au clavier, les flèches passent d’une case à l’autre, Début et Fin vont au bout de la ligne, et Entrée ouvre le détail. L’affichage **Tableau** présente les mêmes données sous forme de tableau accessible.

La heatmap se tient à jour d’elle-même : quand quelqu’un modifie une affectation, une absence, une capacité, un calendrier ou une tâche récurrente, les cases suivent en quelques secondes. La case où vous êtes, le détail ouvert et la position de défilement ne bougent pas.

La même charge, comparée à la capacité et totalisée, figure sur la page d’une équipe et sur celle d’un portefeuille, d’un programme ou d’un projet, dans la carte **Charge et capacité**.

## Trouver qui est disponible

**Charge** › **Disponibilités** répond à des questions comme « qui a 3 jours libres la semaine prochaine dans l’équipe site ? ».

1. Choisissez la **Période** (92 jours au plus) et, au besoin, une **Équipe**.
2. Choisissez ce que vous cherchez : **Jours libres** (jours ouvrés entièrement libres, pas forcément consécutifs) ou **Heures libres** (capacité restante sur la période), et saisissez **Au moins**.
3. Choisissez **Rechercher**.

Les résultats listent les ressources les plus libres d’abord, avec leurs jours libres et leur charge planifiée. Les absences, jours fériés et fermetures sont déduits ; la tolérance de surcharge n’est pas comptée comme du temps libre. **Voir dans la heatmap** ouvre la charge de la ressource.

## Surcharges

À l’enregistrement d’une affectation, chaque jour auquel elle ajoute de la charge est comparé à la capacité de la ressource plus la tolérance de l’organisation (0 % par défaut). Un jour auquel l’affectation n’ajoute rien ne la bloque jamais. Les admins de l’organisation choisissent ce qui se passe dans **Administration** › **Charge** :

- **La refuser** (par défaut) : l’affectation n’est pas enregistrée, et le message liste les jours concernés, par exemple « Capacité dépassée — lun. 14 avr. : 9 h planifiées pour 7 h disponibles (+2 h) ». Réduisez ses segments ou, si votre rôle a la permission de forcer, choisissez **Forcer la surcharge**.
- **L’accepter avec une alerte** : l’affectation est enregistrée et signalée.

Une affectation en surcharge porte un badge **Surcharge** sur le ticket, avec les jours concernés. Une surcharge forcée est tracée dans l’historique du ticket et dans **Administration** › **Surcharges forcées**, que lisent les admins de l’organisation ; le détail de la heatmap indique qui l’a forcée et quand.

Le contrôle tient compte de la charge future des tâches récurrentes, et deux personnes qui affectent la même ressource au même moment ne peuvent pas la surcharger à elles deux.
