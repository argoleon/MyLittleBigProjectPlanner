# Tickets

Tickets hold the work of a project: stories, tasks, bugs, epics and their sub-tasks. This page covers creating and editing tickets, the ticket page, comments, attachments, links, sub-tasks and epics, the history, status changes, the **My tickets** list and changing many tickets at once.

En français : [Tickets](../../fr/user-guide/tickets.md)

## Create a ticket

You create tickets in a project where you hold **Create a ticket**. Select **New ticket**:

- on **My tickets**, where you first choose the **Project**;
- on a project's page, or on a board, for that project.

Then fill in the dialog:

1. Choose the **Type**: the types come from the project's configuration, for example Epic, Story, Task or Bug.
2. Enter the **Summary**, the one line that names the ticket.
3. Optionally, write the **Description**, set the **Priority** (**Medium** by default), the **Assignee**, the **Start** and **Due** dates, and the **Fields of this type** that your configuration adds. Required fields are marked.
4. Select **Create**. The ticket's page opens.

Each ticket gets a key made of its project's key and a number, such as `WEB-12`. The key stays valid if the ticket later moves to another project.

## The ticket page

Open a ticket from any list, board or link. The breadcrumb shows its project and, for a sub-task or a ticket under an epic, its parent.

![The page of the ticket Design the home page: its status and actions, its description, the assignment of its designer, and its details on the right](images/issue.png)

- At the top: the type, the key, the summary, and the actions: the status, **Edit**, **Move**, **Change parent**, **Add a sub-task**, **Log time** and **Watch**. You only see the actions you are allowed to use.
- In the middle: the **Description**, the **Progress** of an epic, the assignments of resources (see [Resources and workload](workload.md)), the **Attachments**, the **Sub-tasks and links**, then three tabs: **Activity**, **Comments** and the time spent (see [Time tracking](time-tracking.md)).
- On the right, the **Details**: **Assignee**, **Reporter**, **Priority**, **Start**, **Due**, the time spent and remaining, the **Fix versions** and the custom fields; then the project the ticket belongs to and when it was created.

The page updates by itself when someone else changes the ticket. If you have a form open at that moment, your input is kept and a message offers to **Reload**.

## Edit a ticket

With **Edit** on the project, select **Edit**. You can change the summary, the description, the priority, the assignee, the dates and the fields of the ticket's type. Select **Save**.

If someone changed the ticket since you opened the form, the application does not overwrite their change: it asks you to reload the ticket, then to make yours again.

The description uses a rich text editor: bold, italic, strikethrough, code, headings, bulleted and numbered lists, quotes, code blocks and links.

## Change the status

The status button at the top of the page shows the current status. Open it to see the transitions the ticket's workflow allows from there, each with the status it leads to; the first one also has its own button. Select a transition to run it.

Some transitions ask for fields first, in a dialog. Others are restricted to some roles or groups, or set a field or the assignee for you: your project configuration decides (see [Administration](administration.md)). Without **Edit** on the project, you see the status without the button.

## Comments

The **Comments** tab lists the comments, oldest first. With **Comment** on the project:

1. Write in **Add a comment**. Type `@` to mention someone: they are notified. Type `#` to refer to another ticket: its key becomes a link.
2. Choose who sees it: **Internal** (the members who see the ticket) or **Public (portal)**, also shown to the requester on the request portal (see [Request portals](portals.md)). Comments are internal by default.
3. Select **Comment**.

You can edit or delete your own comments. The members who administer the project can delete anyone's comment, but never edit it. A deleted comment leaves a trace in the ticket. A comment written by a transition is marked **via the workflow**.

## Attachments

The **Attachments** card holds the ticket's files. With **Edit** on the project, drop files on the card or select **Choose files**.

Each file is scanned by the antivirus before anyone can download it. Its status shows while it waits: **Waiting**, **Scanning**, then **Clean**. An **Infected** file shows the virus found and is never downloadable; a **Rejected** file did not arrive as announced, or the antivirus could not read it to the end (archives nested too deep, or too large once unpacked). The largest file size and your organization's storage quota are set by the people who run the application, 50 MB a file by default.

Files you add are **Internal**. To show one to the requester on the portal, make it **Public** with the button next to it; the same button hides it again. You can remove the files you added while you can edit the project; the project's administrators can remove any. The ticket keeps a trace of every removed file in its activity.

## Sub-tasks, parents and epics

Tickets can sit under other tickets of the same project, as the types of the configuration allow: for example a story under an epic, a sub-task under a story.

- **Add a sub-task** creates a ticket under this one. The button shows when a type of the configuration may sit under the ticket's type.
- **Change parent** moves the ticket under another ticket of its project (**Parent ticket**), or back to the top level. A sub-task always keeps a parent.

An epic's page shows its **Progress**: how many of its tickets are done, in progress or to do. It counts every ticket below the epic, sub-tasks left out, and only those of projects you may see.

## Links between tickets

The **Sub-tasks and links** card lists the sub-tasks and the links of the ticket, with their status. To add a link, select **Link a ticket**, choose how **This ticket** relates to the other, find the **Ticket** by key or by words of its summary, then select **Link**. The other ticket can be in another project. You need **Edit** on both projects.

| Relation | The other side reads |
| --- | --- |
| **Blocks** | **Blocked by** |
| **Depends on** | **Required by** |
| **Duplicates** | **Duplicated by** |
| **Relates to** | **Relates to** |

**Blocks** and **Depends on** are dependencies: the second ticket starts once the first is finished. They carry a lag in working days, which the Gantt chart uses (see [Planning and Gantt](gantt.md)). Change it with the timer button next to the link. Remove a link with the unlink button: it disappears from both tickets.

## Fix versions

**Fix versions** lists the versions of the project the ticket is delivered in. With **Edit** on the project, select the edit button next to it and tick the versions. The project's versions are managed from its page (see [Portfolios, programs and projects](projects.md#manage-the-versions-of-a-project)).

## Move a ticket to another project

Select **Move**, then the **Target project**. You need **Edit** on the ticket's project and **Create a ticket** on the target.

If the two projects use different configurations, map each type and status the target lacks under **Types and statuses of the target project**. The dialog lists the fields whose values will be lost, and the tickets that move: the ticket and its sub-tasks get new keys in the target project, and their former keys keep leading to them. A ticket under a parent leaves it, since the parent stays in its project. Select **Move**.

## Watch a ticket

Select **Watch** to follow a ticket; the button then reads **Watching**, with the number of watchers. Select it again to stop.

Your project configuration decides who is notified of what. By default, the reporter, the assignee and the watchers hear of a new ticket, a status change and a new comment; the assignee hears of being assigned; the people mentioned hear of their mention. You never get a notification for your own change. How you receive them, in the application or by email, is set in your account (see [User guide](README.md)).

## History

The **Activity** tab tells the ticket's story, newest first: who created it, changed which field from what to what, moved it, linked it, attached or removed a file, commented, logged time. Changes made through the API, MCP, the portal or an import say so. For long texts such as the description, select **Show before and after**. **Show older activity** loads the rest.

## My tickets

**My tickets**, in the navigation drawer, lists the tickets assigned to you or reported by you, newest first, with their **Project**, **Status**, **Priority** and the date they were last **Updated**.

![My tickets: the tickets of the website and mobile app projects, with their type, key, summary, project, status, priority and last update](images/tickets.png)

Select **Show more** to load the next ones. The **Export** button saves the whole list as a CSV or Excel file (see [Export a list](search.md#export-a-list)). For any other list of tickets, use the search (see [Search and filters](search.md)).

## Change several tickets at once

From the results of a search, you can change many tickets together.

1. Tick the tickets, or the box in the header to select the loaded ones. When every loaded ticket is selected and the query finds more, **Select all … results** extends the selection to all of them.
2. In the bar that appears, choose:
   - **Modify**: change the **Priority**, the **Assignee**, the **Start date**, the **Due date**, and the custom fields shared by every selected ticket. For each, choose **Keep**, **Set** or **Clear**: only what you choose changes.
   - **Change status**: choose a status among those a transition reaches from the selected tickets, with how many it reaches. Each ticket runs the transition of its own workflow, with its rules.
   - **Move**: choose the target project and map the types and statuses, as for one ticket. Sub-tasks follow their parent; sub-tasks selected without it stay where they are.
3. Confirm.

Each ticket is checked against its own rules. A ticket you may not change, in an archived project, or with no transition to the chosen status is left unchanged, and the others are changed. The report lists the outcome of each ticket: **Changed**, **Already so**, **Left unchanged** with the reason, or **Moved with its parent**, with the new keys of the moved tickets.

Up to 100 tickets, the change is made at once and the report shows straight away. Beyond, up to 10,000 tickets, it runs in the background: select **Follow it** to watch it progress, and you are notified when it is done. The report is kept 7 days, for you only.
